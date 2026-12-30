use thiserror::Error;

#[derive(Debug, Error)]
pub enum SwitchError {
    #[error("Profil '{0}' tidak ditemukan")]
    ProfileNotFound(String),

    #[error("Nama profil '{0}' sudah digunakan. Gunakan opsi overwrite atau pilih nama lain")]
    ProfileAlreadyExists(String),

    #[error("Nama profil tidak boleh kosong")]
    EmptyProfileName,

    #[error("Tidak ada sesi Antigravity aktif yang ditemukan di sistem. Silakan login di Antigravity terlebih dahulu")]
    NoActiveSession,

    #[error("File vault untuk profil '{0}' rusak atau tidak dapat didekripsi: {1}")]
    VaultCorrupted(String, String),

    #[error("Executable Antigravity Desktop tidak ditemukan di '{0}'")]
    DesktopExecutableNotFound(String),

    #[error("Gagal mengakses Windows Credential Manager: {0}")]
    CredentialError(String),

    #[error("Gagal mengenkripsi/mendekripsi data dengan DPAPI: {0}")]
    CryptoError(String),

    #[error("Gagal mengelola proses Antigravity: {0}")]
    ProcessError(String),

    #[error("Gagal membaca/menulis file: {0}")]
    Io(#[from] std::io::Error),

    #[error("Gagal memproses JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, SwitchError>;
