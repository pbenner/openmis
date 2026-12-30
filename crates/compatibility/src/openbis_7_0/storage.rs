//! Versioned native storage interpretation. Physical roots and capabilities are
//! supplied by the caller; native references are never rewritten for relocation.
mod catalog;
mod files;
mod layout;
pub use files::{NativeDownload, NativeFile, NativeFiles, storage_resource};
mod notifications;
mod pathinfo;
pub use pathinfo::{PathinfoEntry, PathinfoRegistration};
mod read_types;
mod reader;
pub use catalog::{
    AuxiliaryCatalog, AuxiliaryIdentity, AuxiliaryKind, IndexedFile, MessageInventory,
};
pub use layout::{CommittedLocation, NativeLocation, ShareBinding, StoreBinding, StoreBindings};
pub use notifications::DatasetCreatedNotification;
pub use read_types::{FileBrowse, FileCursor, FileEntry, FilePage, StorageAvailability};
pub use reader::StorageReader;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    InvalidPath,
    InvalidConfiguration,
    IdentityMismatch,
    NotFound,
    Unavailable,
    Unsupported,
    Capacity,
    StaleCursor,
}
impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native storage: {self:?}")
    }
}
impl std::error::Error for StorageError {}

impl From<super::records::ReadError> for StorageError {
    fn from(value: super::records::ReadError) -> Self {
        use super::records::ReadError;
        match value {
            ReadError::Invalid => Self::InvalidConfiguration,
            ReadError::NotFound => Self::NotFound,
            ReadError::Unavailable => Self::Unavailable,
            ReadError::Capacity => Self::Capacity,
            ReadError::StaleCursor => Self::StaleCursor,
        }
    }
}
