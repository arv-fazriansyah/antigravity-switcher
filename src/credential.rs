use crate::error::{Result, SwitchError};
use crate::models::CredentialEntry;

pub const ANTIGRAVITY_CREDENTIAL_TARGET: &str = "gemini:antigravity-unified";

pub trait CredentialStore: Send + Sync {
    fn read(&self) -> Result<Option<CredentialEntry>>;
    fn write(&self, entry: &CredentialEntry) -> Result<()>;
    fn delete(&self) -> Result<()>;
}

#[derive(Debug, Clone)]
pub struct WindowsCredentialStore {
    target: String,
}

impl Default for WindowsCredentialStore {
    fn default() -> Self {
        Self {
            target: ANTIGRAVITY_CREDENTIAL_TARGET.to_string(),
        }
    }
}

impl WindowsCredentialStore {
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
        }
    }
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
unsafe fn from_wide_ptr(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    Some(String::from_utf16_lossy(slice))
}

#[cfg(windows)]
impl CredentialStore for WindowsCredentialStore {
    fn read(&self) -> Result<Option<CredentialEntry>> {
        use std::ptr::null_mut;
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
        use windows_sys::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target_w = to_wide_null(&self.target);
        let mut cred_ptr: *mut CREDENTIALW = null_mut();

        let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(SwitchError::CredentialError(format!(
                "CredReadW gagal untuk '{}' (code {})",
                self.target, err
            )));
        }

        let entry = unsafe {
            let cred = &*cred_ptr;
            let blob = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
                    .to_vec()
            };
            let user_name = from_wide_ptr(cred.UserName);
            let persist = cred.Persist;
            CredFree(cred_ptr as *const _);
            CredentialEntry {
                user_name,
                blob,
                persist,
            }
        };

        Ok(Some(entry))
    }

    fn write(&self, entry: &CredentialEntry) -> Result<()> {
        use std::ptr::null_mut;
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let mut target_w = to_wide_null(&self.target);
        let mut user_w = entry.user_name.as_deref().map(to_wide_null);
        let mut blob = entry.blob.clone();

        let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = target_w.as_mut_ptr();
        cred.CredentialBlobSize = blob.len() as u32;
        cred.CredentialBlob = if blob.is_empty() {
            null_mut()
        } else {
            blob.as_mut_ptr()
        };
        cred.Persist = if entry.persist == 0 {
            CRED_PERSIST_LOCAL_MACHINE
        } else {
            entry.persist
        };
        cred.UserName = match user_w.as_mut() {
            Some(buf) => buf.as_mut_ptr(),
            None => null_mut(),
        };

        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(SwitchError::CredentialError(format!(
                "CredWriteW gagal untuk '{}' (code {})",
                self.target, err
            )));
        }

        Ok(())
    }

    fn delete(&self) -> Result<()> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
        use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target_w = to_wide_null(&self.target);
        let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(SwitchError::CredentialError(format!(
                "CredDeleteW gagal untuk '{}' (code {})",
                self.target, err
            )));
        }
        Ok(())
    }
}
