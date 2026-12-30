use chrono::Utc;
use uuid::Uuid;

use crate::credential::{CredentialStore, WindowsCredentialStore};
use crate::crypto::{CryptoProvider, DpapiCrypto};
use crate::error::{Result, SwitchError};
use crate::models::{
    AppSettings, NewLoginOutcome, ProfileMeta, ProfileStore, SessionSnapshot, StatusInfo,
    SwitchOutcome,
};
use crate::process::{ProcessManager, WindowsProcessManager};
use crate::session_files::{FsSessionFiles, SessionFiles};
use crate::storage::{VaultStorage, UNSAVED_BACKUP_ID};

pub type SystemAccountManager =
    AccountManager<WindowsCredentialStore, FsSessionFiles, DpapiCrypto, WindowsProcessManager>;

pub struct AccountManager<C, F, K, P>
where
    C: CredentialStore,
    F: SessionFiles,
    K: CryptoProvider,
    P: ProcessManager,
{
    storage: VaultStorage,
    credentials: C,
    session_files: F,
    crypto: K,
    process: P,
}

impl SystemAccountManager {
    pub fn from_system_env() -> Result<Self> {
        Ok(Self::new(
            VaultStorage::from_system_env()?,
            WindowsCredentialStore::default(),
            FsSessionFiles::from_system_env()?,
            DpapiCrypto,
            WindowsProcessManager,
        ))
    }
}

impl<C, F, K, P> AccountManager<C, F, K, P>
where
    C: CredentialStore,
    F: SessionFiles,
    K: CryptoProvider,
    P: ProcessManager,
{
    pub fn new(
        storage: VaultStorage,
        credentials: C,
        session_files: F,
        crypto: K,
        process: P,
    ) -> Self {
        Self {
            storage,
            credentials,
            session_files,
            crypto,
            process,
        }
    }

    pub fn storage(&self) -> &VaultStorage {
        &self.storage
    }

    pub fn load_settings(&self) -> Result<AppSettings> {
        Ok(self.storage.load_store()?.settings)
    }

    pub fn update_settings(&self, settings: AppSettings) -> Result<AppSettings> {
        let mut store = self.storage.load_store()?;
        store.settings = settings.clone();
        self.storage.save_store(&store)?;
        Ok(settings)
    }

    pub fn list_profiles(&self) -> Result<(Vec<ProfileMeta>, Option<String>)> {
        let store = self.storage.load_store()?;
        let (live_fp, live_scope_fp) = self.live_fingerprints()?;
        let active_id =
            resolve_active_profile(&store, live_fp.as_deref(), live_scope_fp.as_deref())
                .map(|p| p.id.clone());
        Ok((store.profiles, active_id))
    }

    pub fn status(&self) -> Result<StatusInfo> {
        let store = self.storage.load_store()?;
        let (live_fp, live_scope_fp) = self.live_fingerprints()?;
        let has_live_session = live_fp.is_some();
        let active_profile =
            resolve_active_profile(&store, live_fp.as_deref(), live_scope_fp.as_deref()).cloned();
        let live_session_unsaved = has_live_session && active_profile.is_none();
        let desktop_running = self.process.is_desktop_running();
        let desktop_exe_path = self
            .process
            .resolve_desktop_exe(store.settings.desktop_exe_path.as_deref())
            .map(|p| p.to_string_lossy().into_owned());

        Ok(StatusInfo {
            active_profile,
            has_live_session,
            live_session_unsaved,
            desktop_running,
            desktop_exe_path,
            total_profiles: store.profiles.len(),
        })
    }

    pub fn save_current(
        &self,
        name: &str,
        email: Option<String>,
        notes: Option<String>,
        overwrite: bool,
    ) -> Result<ProfileMeta> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(SwitchError::EmptyProfileName);
        }

        let snapshot = self
            .capture_live_session()?
            .ok_or(SwitchError::NoActiveSession)?;
        let fingerprint = snapshot.fingerprint();
        let scope_fingerprint = snapshot.scope_fingerprint();
        let now = Utc::now();

        let mut store = self.storage.load_store()?;
        let clean_email = normalize_opt(email);
        let clean_notes = normalize_opt(notes);

        if let Some(existing) = store
            .profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(clean_name))
        {
            if !overwrite {
                return Err(SwitchError::ProfileAlreadyExists(clean_name.to_string()));
            }
            self.write_snapshot(&existing.id, &snapshot)?;
            existing.name = clean_name.to_string();
            if clean_email.is_some() {
                existing.email = clean_email;
            }
            if clean_notes.is_some() {
                existing.notes = clean_notes;
            }
            existing.updated_at = now;
            existing.last_used_at = Some(now);
            existing.fingerprint = fingerprint;
            existing.scope_fingerprint = scope_fingerprint;
            let updated = existing.clone();
            store.active_profile_id = Some(updated.id.clone());
            self.storage.save_store(&store)?;
            return Ok(updated);
        }

        let id = Uuid::new_v4().to_string();
        self.write_snapshot(&id, &snapshot)?;

        let meta = ProfileMeta {
            id: id.clone(),
            name: clean_name.to_string(),
            email: clean_email,
            notes: clean_notes,
            created_at: now,
            updated_at: now,
            last_used_at: Some(now),
            fingerprint,
            scope_fingerprint,
        };

        store.profiles.push(meta.clone());
        store.active_profile_id = Some(id);
        self.storage.save_store(&store)?;
        Ok(meta)
    }

    pub fn switch_to(
        &self,
        name_or_id: &str,
        relaunch_override: Option<bool>,
    ) -> Result<SwitchOutcome> {
        let mut store = self.storage.load_store()?;
        let target_idx = find_profile_index(&store, name_or_id)
            .ok_or_else(|| SwitchError::ProfileNotFound(name_or_id.to_string()))?;

        let target_id = store.profiles[target_idx].id.clone();
        let target_name = store.profiles[target_idx].name.clone();

        // 1. Validate & decrypt target snapshot BEFORE touching live system state
        let mut target_snapshot = self.read_snapshot(&target_id, &target_name)?;

        // 2. Preserve current live session (refresh matching profile or back up unsaved session)
        let (refreshed_previous_profile, backed_up_unsaved_session) =
            self.preserve_live_session(&mut store)?;

        // If we just refreshed the target profile itself (e.g. "Buka Ulang" on active profile),
        // reload the freshly captured snapshot so we never roll back a rotated OAuth token!
        if refreshed_previous_profile
            .as_deref()
            .is_some_and(|prev| prev.eq_ignore_ascii_case(&target_name))
        {
            target_snapshot = self.read_snapshot(&target_id, &target_name)?;
        }

        // 3. Close Antigravity Desktop so file locks & in-memory sessions are released
        let closed_desktop_processes = self.process.close_desktop()?;

        // 4. Apply target session (Credential Manager + unified session files)
        self.apply_snapshot(&target_snapshot)?;

        // 5. Update metadata
        let now = Utc::now();
        store.profiles[target_idx].last_used_at = Some(now);
        store.active_profile_id = Some(target_id);
        let switched_to = store.profiles[target_idx].clone();
        self.storage.save_store(&store)?;

        // 6. Relaunch Antigravity Desktop if requested
        let should_relaunch = relaunch_override.unwrap_or(store.settings.auto_relaunch_desktop);
        let mut relaunched_desktop = false;
        if should_relaunch {
            self.process
                .launch_desktop(store.settings.desktop_exe_path.as_deref())?;
            relaunched_desktop = true;
        }

        Ok(SwitchOutcome {
            switched_to,
            closed_desktop_processes,
            relaunched_desktop,
            backed_up_unsaved_session,
            refreshed_previous_profile,
        })
    }

    pub fn new_login(&self, relaunch_override: Option<bool>) -> Result<NewLoginOutcome> {
        let mut store = self.storage.load_store()?;

        let (refreshed_previous_profile, backed_up_unsaved_session) =
            self.preserve_live_session(&mut store)?;

        let closed_desktop_processes = self.process.close_desktop()?;

        // Clear live unified session so Antigravity starts signed out
        self.credentials.delete()?;
        self.session_files.write_unified_session(None)?;
        self.session_files.write_credential_user_scope(None)?;

        store.active_profile_id = None;
        self.storage.save_store(&store)?;

        let should_relaunch = relaunch_override.unwrap_or(true);
        let mut relaunched_desktop = false;
        if should_relaunch {
            self.process
                .launch_desktop(store.settings.desktop_exe_path.as_deref())?;
            relaunched_desktop = true;
        }

        Ok(NewLoginOutcome {
            closed_desktop_processes,
            relaunched_desktop,
            backed_up_unsaved_session,
            refreshed_previous_profile,
        })
    }

    pub fn rename_profile(&self, old_name_or_id: &str, new_name: &str) -> Result<ProfileMeta> {
        let clean_new = new_name.trim();
        if clean_new.is_empty() {
            return Err(SwitchError::EmptyProfileName);
        }

        let mut store = self.storage.load_store()?;
        let idx = find_profile_index(&store, old_name_or_id)
            .ok_or_else(|| SwitchError::ProfileNotFound(old_name_or_id.to_string()))?;

        let duplicate = store
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| i != idx && p.name.eq_ignore_ascii_case(clean_new));
        if duplicate {
            return Err(SwitchError::ProfileAlreadyExists(clean_new.to_string()));
        }

        store.profiles[idx].name = clean_new.to_string();
        store.profiles[idx].updated_at = Utc::now();
        let updated = store.profiles[idx].clone();
        self.storage.save_store(&store)?;
        Ok(updated)
    }

    pub fn update_profile_meta(
        &self,
        name_or_id: &str,
        new_name: &str,
        email: Option<String>,
        notes: Option<String>,
    ) -> Result<ProfileMeta> {
        let clean_new = new_name.trim();
        if clean_new.is_empty() {
            return Err(SwitchError::EmptyProfileName);
        }

        let mut store = self.storage.load_store()?;
        let idx = find_profile_index(&store, name_or_id)
            .ok_or_else(|| SwitchError::ProfileNotFound(name_or_id.to_string()))?;

        let duplicate = store
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| i != idx && p.name.eq_ignore_ascii_case(clean_new));
        if duplicate {
            return Err(SwitchError::ProfileAlreadyExists(clean_new.to_string()));
        }

        store.profiles[idx].name = clean_new.to_string();
        store.profiles[idx].email = normalize_opt(email);
        store.profiles[idx].notes = normalize_opt(notes);
        store.profiles[idx].updated_at = Utc::now();
        let updated = store.profiles[idx].clone();
        self.storage.save_store(&store)?;
        Ok(updated)
    }

    pub fn remove_profile(&self, name_or_id: &str) -> Result<ProfileMeta> {
        let mut store = self.storage.load_store()?;
        let idx = find_profile_index(&store, name_or_id)
            .ok_or_else(|| SwitchError::ProfileNotFound(name_or_id.to_string()))?;

        let removed = store.profiles.remove(idx);
        if store.active_profile_id.as_deref() == Some(removed.id.as_str()) {
            store.active_profile_id = None;
        }
        self.storage.delete_vault(&removed.id)?;
        self.storage.save_store(&store)?;
        Ok(removed)
    }

    pub fn launch_desktop(&self) -> Result<()> {
        let store = self.storage.load_store()?;
        self.process
            .launch_desktop(store.settings.desktop_exe_path.as_deref())
    }

    fn capture_live_session(&self) -> Result<Option<SessionSnapshot>> {
        let Some(credential) = self.credentials.read()? else {
            return Ok(None);
        };
        let unified_session_file = self.session_files.read_unified_session()?;
        let credential_user_scope_file = self.session_files.read_credential_user_scope()?;

        Ok(Some(SessionSnapshot {
            credential,
            unified_session_file,
            credential_user_scope_file,
            captured_at: Utc::now(),
        }))
    }

    fn live_fingerprints(&self) -> Result<(Option<String>, Option<String>)> {
        let Some(live) = self.capture_live_session()? else {
            return Ok((None, None));
        };
        Ok((Some(live.fingerprint()), live.scope_fingerprint()))
    }

    fn write_snapshot(&self, id: &str, snapshot: &SessionSnapshot) -> Result<()> {
        let serialized = serde_json::to_vec(snapshot)?;
        let encrypted = self.crypto.protect(&serialized)?;
        self.storage.write_vault_bytes(id, &encrypted)
    }

    fn read_snapshot(&self, id: &str, display_name: &str) -> Result<SessionSnapshot> {
        let encrypted = self
            .storage
            .read_vault_bytes(id)
            .map_err(|e| SwitchError::VaultCorrupted(display_name.to_string(), e.to_string()))?;
        let decrypted = self
            .crypto
            .unprotect(&encrypted)
            .map_err(|e| SwitchError::VaultCorrupted(display_name.to_string(), e.to_string()))?;
        let snapshot: SessionSnapshot = serde_json::from_slice(&decrypted)
            .map_err(|e| SwitchError::VaultCorrupted(display_name.to_string(), e.to_string()))?;
        Ok(snapshot)
    }

    fn apply_snapshot(&self, snapshot: &SessionSnapshot) -> Result<()> {
        self.credentials.write(&snapshot.credential)?;
        self.session_files
            .write_unified_session(snapshot.unified_session_file.as_deref())?;
        self.session_files
            .write_credential_user_scope(snapshot.credential_user_scope_file.as_deref())?;
        Ok(())
    }

    fn preserve_live_session(
        &self,
        store: &mut ProfileStore,
    ) -> Result<(Option<String>, bool)> {
        let Some(live) = self.capture_live_session()? else {
            return Ok((None, false));
        };
        let live_fp = live.fingerprint();
        let live_scope_fp = live.scope_fingerprint();

        if let Some(matched_id) =
            resolve_active_profile(store, Some(&live_fp), live_scope_fp.as_deref())
                .map(|p| p.id.clone())
        {
            if let Some(matched) = store.profiles.iter_mut().find(|p| p.id == matched_id) {
                self.write_snapshot(&matched.id, &live)?;
                matched.fingerprint = live_fp;
                matched.scope_fingerprint = live_scope_fp;
                matched.updated_at = Utc::now();
                return Ok((Some(matched.name.clone()), false));
            }
        }

        self.write_snapshot(UNSAVED_BACKUP_ID, &live)?;
        Ok((None, true))
    }
}

fn resolve_active_profile<'a>(
    store: &'a ProfileStore,
    live_fp: Option<&str>,
    live_scope_fp: Option<&str>,
) -> Option<&'a ProfileMeta> {
    let fp = live_fp?;

    // 1. Exact credential blob fingerprint match (prefer active_profile_id if tied)
    if let Some(active_id) = store.active_profile_id.as_deref() {
        if let Some(p) = store
            .profiles
            .iter()
            .find(|p| p.id == active_id && p.fingerprint == fp)
        {
            return Some(p);
        }
    }
    if let Some(p) = store.profiles.iter().find(|p| p.fingerprint == fp) {
        return Some(p);
    }

    // 2. Scope/unified-session fingerprint match (handles OAuth access-token refresh)
    if let Some(sfp) = live_scope_fp {
        if let Some(active_id) = store.active_profile_id.as_deref() {
            if let Some(p) = store
                .profiles
                .iter()
                .find(|p| p.id == active_id && p.scope_fingerprint.as_deref() == Some(sfp))
            {
                return Some(p);
            }
        }
        if let Some(p) = store
            .profiles
            .iter()
            .find(|p| p.scope_fingerprint.as_deref() == Some(sfp))
        {
            return Some(p);
        }
    }

    // 3. Fallback to active_profile_id ONLY when we cannot prove a different account signed in
    //    (i.e. legacy profile without scope_fingerprint, or scope files absent).
    //    If both stored and live scope_fingerprints exist and DIFFER, the user manually
    //    signed into a different Google account inside Antigravity -> treat as unsaved!
    if let Some(active_id) = store.active_profile_id.as_deref() {
        if let Some(p) = store.profiles.iter().find(|p| p.id == active_id) {
            let scope_mismatch = matches!(
                (p.scope_fingerprint.as_deref(), live_scope_fp),
                (Some(stored), Some(live)) if stored != live
            );
            if !scope_mismatch {
                return Some(p);
            }
        }
    }

    None
}

fn find_profile_index(store: &ProfileStore, name_or_id: &str) -> Option<usize> {
    let needle = name_or_id.trim();
    store
        .profiles
        .iter()
        .position(|p| p.name.eq_ignore_ascii_case(needle) || p.id == needle)
}

fn normalize_opt(val: Option<String>) -> Option<String> {
    val.and_then(|s| {
        let trimmed = s.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CredentialEntry;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tempfile::TempDir;

    struct MockCreds(Mutex<Option<CredentialEntry>>);
    impl MockCreds {
        fn with_token(token: &[u8]) -> Self {
            Self(Mutex::new(Some(CredentialEntry {
                user_name: Some("user".to_string()),
                blob: token.to_vec(),
                persist: 2,
            })))
        }
        fn empty() -> Self {
            Self(Mutex::new(None))
        }
        fn set_token(&self, token: &[u8]) {
            *self.0.lock().unwrap() = Some(CredentialEntry {
                user_name: Some("user".to_string()),
                blob: token.to_vec(),
                persist: 2,
            });
        }
        fn current_blob(&self) -> Option<Vec<u8>> {
            self.0.lock().unwrap().as_ref().map(|c| c.blob.clone())
        }
    }
    impl CredentialStore for MockCreds {
        fn read(&self) -> Result<Option<CredentialEntry>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write(&self, entry: &CredentialEntry) -> Result<()> {
            *self.0.lock().unwrap() = Some(entry.clone());
            Ok(())
        }
        fn delete(&self) -> Result<()> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    struct MockSessionFiles {
        unified: Mutex<Option<Vec<u8>>>,
        scope: Mutex<Option<Vec<u8>>>,
    }
    impl MockSessionFiles {
        fn new(unified: Option<&[u8]>, scope: Option<&[u8]>) -> Self {
            Self {
                unified: Mutex::new(unified.map(|b| b.to_vec())),
                scope: Mutex::new(scope.map(|b| b.to_vec())),
            }
        }
    }
    impl SessionFiles for MockSessionFiles {
        fn read_unified_session(&self) -> Result<Option<Vec<u8>>> {
            Ok(self.unified.lock().unwrap().clone())
        }
        fn write_unified_session(&self, data: Option<&[u8]>) -> Result<()> {
            *self.unified.lock().unwrap() = data.map(|b| b.to_vec());
            Ok(())
        }
        fn read_credential_user_scope(&self) -> Result<Option<Vec<u8>>> {
            Ok(self.scope.lock().unwrap().clone())
        }
        fn write_credential_user_scope(&self, data: Option<&[u8]>) -> Result<()> {
            *self.scope.lock().unwrap() = data.map(|b| b.to_vec());
            Ok(())
        }
    }

    struct MockCrypto;
    impl CryptoProvider for MockCrypto {
        fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
            let mut out = b"ENC:".to_vec();
            out.extend_from_slice(plaintext);
            Ok(out)
        }
        fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>> {
            ciphertext
                .strip_prefix(b"ENC:")
                .map(|s| s.to_vec())
                .ok_or_else(|| SwitchError::CryptoError("bad magic".to_string()))
        }
    }

    struct MockProcess {
        running: Mutex<bool>,
        close_calls: Mutex<usize>,
        launch_calls: Mutex<usize>,
    }
    impl MockProcess {
        fn new(running: bool) -> Self {
            Self {
                running: Mutex::new(running),
                close_calls: Mutex::new(0),
                launch_calls: Mutex::new(0),
            }
        }
    }
    impl ProcessManager for MockProcess {
        fn is_desktop_running(&self) -> bool {
            *self.running.lock().unwrap()
        }
        fn close_desktop(&self) -> Result<usize> {
            *self.close_calls.lock().unwrap() += 1;
            let mut r = self.running.lock().unwrap();
            if *r {
                *r = false;
                Ok(2)
            } else {
                Ok(0)
            }
        }
        fn launch_desktop(&self, _custom_path: Option<&str>) -> Result<()> {
            *self.launch_calls.lock().unwrap() += 1;
            *self.running.lock().unwrap() = true;
            Ok(())
        }
        fn resolve_desktop_exe(&self, _custom_path: Option<&str>) -> Option<PathBuf> {
            Some(PathBuf::from("C:\\Mock\\Antigravity.exe"))
        }
    }

    fn setup(
        token: Option<&[u8]>,
    ) -> (
        TempDir,
        AccountManager<MockCreds, MockSessionFiles, MockCrypto, MockProcess>,
    ) {
        let dir = TempDir::new().unwrap();
        let storage = VaultStorage::new(dir.path().to_path_buf());
        let creds = match token {
            Some(t) => MockCreds::with_token(t),
            None => MockCreds::empty(),
        };
        let files = MockSessionFiles::new(Some(b"unified-a"), Some(b"scope-a"));
        let manager = AccountManager::new(storage, creds, files, MockCrypto, MockProcess::new(true));
        (dir, manager)
    }

    #[test]
    fn save_and_switch_between_two_accounts() {
        let (_dir, mgr) = setup(Some(b"token-personal"));
        let p1 = mgr
            .save_current(
                "Personal",
                Some("me@gmail.com".into()),
                Some("Pro".into()),
                false,
            )
            .unwrap();
        assert_eq!(p1.name, "Personal");

        // Simulate logging into Work account
        mgr.credentials.set_token(b"token-work");
        mgr.session_files
            .write_unified_session(Some(b"unified-work"))
            .unwrap();
        mgr.session_files
            .write_credential_user_scope(Some(b"scope-work"))
            .unwrap();

        let p2 = mgr
            .save_current("Work", Some("me@company.com".into()), None, false)
            .unwrap();
        assert_eq!(p2.name, "Work");

        // Switch back to Personal
        let outcome = mgr.switch_to("personal", None).unwrap();
        assert_eq!(outcome.switched_to.name, "Personal");
        assert_eq!(outcome.closed_desktop_processes, 2);
        assert!(outcome.relaunched_desktop);
        assert_eq!(outcome.refreshed_previous_profile.as_deref(), Some("Work"));
        assert!(!outcome.backed_up_unsaved_session);

        assert_eq!(
            mgr.credentials.current_blob().as_deref(),
            Some(b"token-personal".as_slice())
        );
        assert_eq!(
            mgr.session_files.read_unified_session().unwrap().as_deref(),
            Some(b"unified-a".as_slice())
        );
        assert_eq!(
            mgr.status().unwrap().active_profile.unwrap().name,
            "Personal"
        );
    }

    #[test]
    fn duplicate_name_rejected_without_overwrite() {
        let (_dir, mgr) = setup(Some(b"token-1"));
        mgr.save_current("Personal", None, None, false).unwrap();
        let err = mgr
            .save_current("personal", None, None, false)
            .unwrap_err();
        assert!(matches!(err, SwitchError::ProfileAlreadyExists(_)));

        // Overwrite succeeds
        mgr.credentials.set_token(b"token-1-refreshed");
        let updated = mgr
            .save_current("Personal", Some("new@gmail.com".into()), None, true)
            .unwrap();
        assert_eq!(updated.email.as_deref(), Some("new@gmail.com"));
    }

    #[test]
    fn unsaved_live_session_is_backed_up_before_switch() {
        let (_dir, mgr) = setup(Some(b"token-a"));
        mgr.save_current("AkunA", None, None, false).unwrap();

        // Simulate user manually signed out and into an unsaved account
        let mut store = mgr.storage.load_store().unwrap();
        store.active_profile_id = None;
        mgr.storage.save_store(&store).unwrap();
        mgr.credentials.set_token(b"token-unsaved");
        mgr.session_files
            .write_unified_session(Some(b"unified-unsaved"))
            .unwrap();
        mgr.session_files
            .write_credential_user_scope(Some(b"scope-unsaved"))
            .unwrap();

        assert!(mgr.status().unwrap().live_session_unsaved);

        let outcome = mgr.switch_to("AkunA", Some(false)).unwrap();
        assert!(outcome.backed_up_unsaved_session);
        assert!(!outcome.relaunched_desktop);
        assert!(mgr.storage.vault_path(UNSAVED_BACKUP_ID).exists());
    }

    #[test]
    fn token_refresh_keeps_active_profile_recognized() {
        let (_dir, mgr) = setup(Some(b"token-initial"));
        mgr.save_current("Personal", None, None, false).unwrap();

        // Simulate Antigravity refreshing its OAuth access token in-place
        mgr.credentials.set_token(b"token-refreshed-by-antigravity");

        let status = mgr.status().unwrap();
        assert!(!status.live_session_unsaved);
        assert_eq!(status.active_profile.unwrap().name, "Personal");
    }

    #[test]
    fn switching_to_already_active_profile_keeps_refreshed_token() {
        let (_dir, mgr) = setup(Some(b"token-v1"));
        mgr.save_current("Personal", None, None, false).unwrap();

        // Simulate OAuth token refresh while Personal is active
        mgr.credentials.set_token(b"token-v2-refreshed");

        // Re-launching / switching to Personal must NOT roll back to token-v1
        let outcome = mgr.switch_to("Personal", Some(false)).unwrap();
        assert_eq!(outcome.switched_to.name, "Personal");
        assert_eq!(
            mgr.credentials.current_blob().as_deref(),
            Some(b"token-v2-refreshed".as_slice())
        );
    }

    #[test]
    fn manual_account_change_with_different_scope_does_not_overwrite_saved_profile() {
        let (_dir, mgr) = setup(Some(b"token-personal"));
        mgr.save_current("Personal", None, None, false).unwrap();

        // User manually signs out inside Antigravity and signs into a brand new Google account
        // (both credential blob AND user-scope files change, while active_profile_id is still Personal)
        mgr.credentials.set_token(b"token-brand-new-account");
        mgr.session_files
            .write_unified_session(Some(b"unified-brand-new"))
            .unwrap();
        mgr.session_files
            .write_credential_user_scope(Some(b"scope-brand-new"))
            .unwrap();

        // Must be detected as unsaved (NOT misidentified as Personal!)
        let status = mgr.status().unwrap();
        assert!(status.live_session_unsaved);
        assert!(status.active_profile.is_none());

        // Switching back to Personal must back up the unsaved account and restore Personal's original token!
        let outcome = mgr.switch_to("Personal", Some(false)).unwrap();
        assert!(outcome.backed_up_unsaved_session);
        assert!(outcome.refreshed_previous_profile.is_none());
        assert_eq!(
            mgr.credentials.current_blob().as_deref(),
            Some(b"token-personal".as_slice())
        );
    }

    #[test]
    fn corrupted_vault_leaves_live_session_untouched() {
        let (_dir, mgr) = setup(Some(b"token-good"));
        let p = mgr.save_current("Target", None, None, false).unwrap();

        // Corrupt the vault file
        mgr.storage
            .write_vault_bytes(&p.id, b"CORRUPTED_BYTES")
            .unwrap();

        mgr.credentials.set_token(b"token-live");
        let err = mgr.switch_to("Target", None).unwrap_err();
        assert!(matches!(err, SwitchError::VaultCorrupted(_, _)));

        // Live credential and running desktop must remain untouched
        assert_eq!(
            mgr.credentials.current_blob().as_deref(),
            Some(b"token-live".as_slice())
        );
        assert_eq!(*mgr.process.close_calls.lock().unwrap(), 0);
    }

    #[test]
    fn new_login_clears_session_and_relaunches() {
        let (_dir, mgr) = setup(Some(b"token-a"));
        mgr.save_current("AkunA", None, None, false).unwrap();

        let outcome = mgr.new_login(None).unwrap();
        assert_eq!(outcome.closed_desktop_processes, 2);
        assert!(outcome.relaunched_desktop);
        assert_eq!(outcome.refreshed_previous_profile.as_deref(), Some("AkunA"));
        assert!(mgr.credentials.current_blob().is_none());
        assert!(mgr.session_files.read_unified_session().unwrap().is_none());
        assert!(mgr
            .session_files
            .read_credential_user_scope()
            .unwrap()
            .is_none());
    }

    #[test]
    fn rename_and_remove_profile() {
        let (_dir, mgr) = setup(Some(b"token-a"));
        let p = mgr.save_current("OldName", None, None, false).unwrap();
        let renamed = mgr.rename_profile("OldName", "NewName").unwrap();
        assert_eq!(renamed.name, "NewName");
        assert!(mgr.storage.vault_path(&p.id).exists());

        let removed = mgr.remove_profile("newname").unwrap();
        assert_eq!(removed.id, p.id);
        assert!(!mgr.storage.vault_path(&p.id).exists());
        assert_eq!(mgr.list_profiles().unwrap().0.len(), 0);
    }
}
