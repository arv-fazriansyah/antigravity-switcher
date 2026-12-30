use crate::error::{Result, SwitchError};

pub trait CryptoProvider: Send + Sync {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>>;
}

#[derive(Debug, Default, Clone)]
pub struct DpapiCrypto;

#[cfg(windows)]
impl CryptoProvider for DpapiCrypto {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len() as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        if ok == 0 {
            return Err(SwitchError::CryptoError(format!(
                "CryptProtectData gagal (OS error: {})",
                std::io::Error::last_os_error()
            )));
        }

        let protected = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pbData as *mut _);
            vec
        };

        Ok(protected)
    }

    fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len() as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        if ok == 0 {
            return Err(SwitchError::CryptoError(format!(
                "CryptUnprotectData gagal (OS error: {})",
                std::io::Error::last_os_error()
            )));
        }

        let plaintext = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pbData as *mut _);
            vec
        };

        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip() {
        let crypto = DpapiCrypto;
        let secret = b"antigravity-test-payload-12345";
        let encrypted = crypto.protect(secret).expect("protect should succeed");
        assert_ne!(encrypted.as_slice(), secret);
        let decrypted = crypto.unprotect(&encrypted).expect("unprotect should succeed");
        assert_eq!(decrypted.as_slice(), secret);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_rejects_corrupted_bytes() {
        let crypto = DpapiCrypto;
        let res = crypto.unprotect(b"not-valid-dpapi-blob");
        assert!(res.is_err());
    }
}
