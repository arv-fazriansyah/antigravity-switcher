pub mod credential;
pub mod crypto;
pub mod error;
pub mod manager;
pub mod models;
pub mod process;
pub mod session_files;
pub mod storage;

pub use error::{Result, SwitchError};
pub use manager::{AccountManager, SystemAccountManager};
pub use models::{
    AppSettings, CredentialEntry, NewLoginOutcome, ProfileMeta, ProfileStore, SessionSnapshot,
    StatusInfo, SwitchOutcome,
};
