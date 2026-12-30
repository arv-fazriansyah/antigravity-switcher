use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::models::ProfileStore;

pub const UNSAVED_BACKUP_ID: &str = "_last_unsaved";

pub fn resolve_data_dir() -> Result<PathBuf> {
    if let Ok(custom) = std::env::var("AGY_SWITCH_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let local_app_data = std::env::var_os("LOCALAPPDATA").ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Environment variable LOCALAPPDATA tidak ditemukan",
        )
    })?;

    Ok(PathBuf::from(local_app_data).join("agy-switch"))
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp_name = format!(".{}.{}.tmp", file_name, uuid::Uuid::new_v4());
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, data)?;

    // On Windows, fs::rename fails if target exists; use unique backup name to avoid
    // collisions when GUI, Tray, or CLI write concurrently.
    if path.exists() {
        let backup_path =
            path.with_file_name(format!(".{}.{}.bak", file_name, uuid::Uuid::new_v4()));
        fs::rename(path, &backup_path)?;
        if let Err(e) = fs::rename(&tmp_path, path) {
            let _ = fs::rename(&backup_path, path);
            let _ = fs::remove_file(&tmp_path);
            return Err(e.into());
        }
        let _ = fs::remove_file(&backup_path);
    } else {
        fs::rename(&tmp_path, path)?;
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub struct VaultStorage {
    base_dir: PathBuf,
}

impl VaultStorage {
    pub fn new(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }

    pub fn from_system_env() -> Result<Self> {
        Ok(Self::new(resolve_data_dir()?))
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn profiles_path(&self) -> PathBuf {
        self.base_dir.join("profiles.json")
    }

    pub fn vault_path(&self, id: &str) -> PathBuf {
        self.base_dir.join("vault").join(format!("{}.bin", id))
    }

    pub fn load_store(&self) -> Result<ProfileStore> {
        let path = self.profiles_path();
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProfileStore::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_store(&self, store: &ProfileStore) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(store)?;
        write_atomic(&self.profiles_path(), &bytes)
    }

    pub fn write_vault_bytes(&self, id: &str, encrypted_bytes: &[u8]) -> Result<()> {
        write_atomic(&self.vault_path(id), encrypted_bytes)
    }

    pub fn read_vault_bytes(&self, id: &str) -> Result<Vec<u8>> {
        Ok(fs::read(self.vault_path(id))?)
    }

    pub fn delete_vault(&self, id: &str) -> Result<()> {
        match fs::remove_file(self.vault_path(id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
