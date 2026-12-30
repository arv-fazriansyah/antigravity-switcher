use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CredentialEntry {
    pub user_name: Option<String>,
    pub blob: Vec<u8>,
    pub persist: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub credential: CredentialEntry,
    pub unified_session_file: Option<Vec<u8>>,
    pub credential_user_scope_file: Option<Vec<u8>>,
    pub captured_at: DateTime<Utc>,
}

impl SessionSnapshot {
    /// Stable SHA-256 fingerprint of the credential blob (non-reversible, safe to store in metadata).
    pub fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(&self.credential.blob);
        hex::encode(hasher.finalize())
    }

    /// Secondary SHA-256 fingerprint of the user-scope / unified-session files,
    /// which typically remain stable even when OAuth access tokens rotate.
    pub fn scope_fingerprint(&self) -> Option<String> {
        if self.unified_session_file.is_none() && self.credential_user_scope_file.is_none() {
            return None;
        }
        let mut hasher = Sha256::new();
        if let Some(u) = &self.unified_session_file {
            hasher.update(b"unified:");
            hasher.update(u);
        }
        if let Some(s) = &self.credential_user_scope_file {
            hasher.update(b"|scope:");
            hasher.update(s);
        }
        Some(hex::encode(hasher.finalize()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub last_used_at: Option<DateTime<Utc>>,
    pub fingerprint: String,
    #[serde(default)]
    pub scope_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub auto_relaunch_desktop: bool,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default)]
    pub desktop_exe_path: Option<String>,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_relaunch_desktop: true,
            always_on_top: true,
            desktop_exe_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileStore {
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub profiles: Vec<ProfileMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusInfo {
    pub active_profile: Option<ProfileMeta>,
    pub has_live_session: bool,
    pub live_session_unsaved: bool,
    pub desktop_running: bool,
    pub desktop_exe_path: Option<String>,
    pub total_profiles: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchOutcome {
    pub switched_to: ProfileMeta,
    pub closed_desktop_processes: usize,
    pub relaunched_desktop: bool,
    pub backed_up_unsaved_session: bool,
    pub refreshed_previous_profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewLoginOutcome {
    pub closed_desktop_processes: usize,
    pub relaunched_desktop: bool,
    pub backed_up_unsaved_session: bool,
    pub refreshed_previous_profile: Option<String>,
}
