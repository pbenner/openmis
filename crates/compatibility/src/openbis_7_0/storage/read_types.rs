use openmis_domain::entities::dataset::{ContentCopy, Storage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageAvailability {
    Available,
    Unavailable,
    Archived,
    External,
    Container,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub directory: bool,
    /// Directories have zero size, matching the native file API; path-info's
    /// aggregate directory sizes are not lengths of downloadable files.
    pub size: Option<u64>,
    pub modified_unix_micros: Option<i64>,
    pub crc32: Option<u32>,
    /// Native opaque checksum text; never labelled SHA-256 without verification.
    pub checksum: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileCursor {
    pub(super) principal: String,
    pub(super) dataset: String,
    pub(super) after: String,
    pub(super) revision: String,
}
#[derive(Debug, Clone)]
pub struct FileBrowse {
    pub after: Option<FileCursor>,
    pub limit: u32,
}
impl FileBrowse {
    pub fn first(limit: u32) -> Self {
        Self { after: None, limit }
    }
}
#[derive(Debug)]
pub struct FilePage {
    pub items: Vec<FileEntry>,
    pub next: Option<FileCursor>,
    pub revision: String,
    pub availability: StorageAvailability,
    /// Preserves unavailable, archive, and external locators without fetching or
    /// rewriting them. Transport mapping must not expose configured OS roots.
    pub native_storage: Storage,
    pub external_references: Vec<ContentCopy>,
    /// An absent index is not evidence that an unavailable dataset has no files.
    pub index_available: bool,
}
