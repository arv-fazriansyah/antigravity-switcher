use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::storage::write_atomic;

pub trait SessionFiles: Send + Sync {
    fn read_unified_session(&self) -> Result<Option<Vec<u8>>>;
    fn write_unified_session(&self, data: Option<&[u8]>) -> Result<()>;
    fn read_credential_user_scope(&self) -> Result<Option<Vec<u8>>>;
    fn write_credential_user_scope(&self, data: Option<&[u8]>) -> Result<()>;
}

#[derive(Debug, Clone)]
pub struct FsSessionFiles {
    unified_session_path: PathBuf,
    credential_user_scope_path: PathBuf,
}

impl FsSessionFiles {
    pub fn from_system_env() -> Result<Self> {
        let user_profile = std::env::var_os("USERPROFILE").ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Environment variable USERPROFILE tidak ditemukan",
            )
        })?;
        let app_data = std::env::var_os("APPDATA").ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Environment variable APPDATA tidak ditemukan",
            )
        })?;

        let unified_session_path = PathBuf::from(user_profile)
            .join(".gemini")
            .join("antigravity-unified-session")
            .join("antigravity-unified-session");

        let credential_user_scope_path = PathBuf::from(app_data)
            .join("Antigravity")
            .join("credential-user-scope");

        Ok(Self {
            unified_session_path,
            credential_user_scope_path,
        })
    }

    pub fn new(unified_session_path: PathBuf, credential_user_scope_path: PathBuf) -> Self {
        Self {
            unified_session_path,
            credential_user_scope_path,
        }
    }

    fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn write_optional(path: &Path, data: Option<&[u8]>) -> Result<()> {
        match data {
            Some(bytes) => write_atomic(path, bytes),
            None => match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.into()),
            },
        }
    }
}

impl SessionFiles for FsSessionFiles {
    fn read_unified_session(&self) -> Result<Option<Vec<u8>>> {
        Self::read_optional(&self.unified_session_path)
    }

    fn write_unified_session(&self, data: Option<&[u8]>) -> Result<()> {
        Self::write_optional(&self.unified_session_path, data)
    }

    fn read_credential_user_scope(&self) -> Result<Option<Vec<u8>>> {
        Self::read_optional(&self.credential_user_scope_path)
    }

    fn write_credential_user_scope(&self, data: Option<&[u8]>) -> Result<()> {
        Self::write_optional(&self.credential_user_scope_path, data)
    }
}
