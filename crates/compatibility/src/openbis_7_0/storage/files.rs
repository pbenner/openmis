//! Injected committed filesystem capabilities. Native adapters interpret metadata;
//! platform implementations enforce root identity, path containment and pinning.
use super::{CommittedLocation, StorageError};
use std::future::Future;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFile {
    pub path: String,
    pub directory: bool,
    pub size: u64,
    pub modified_unix_micros: Option<i64>,
    pub revision: String,
}
pub fn storage_resource(resource: &str) -> String {
    format!("native-storage:{}:{resource}", resource.len())
}
pub trait NativeDownload: Send {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn sha256(&self) -> Option<&str>;
    fn read_chunk(
        &mut self,
        offset: u64,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, StorageError>> + Send;
}
pub trait NativeFiles<P: Send + Sync>: Send + Sync {
    type Download: NativeDownload;
    fn inventory(
        &self,
        permit: &P,
        location: &CommittedLocation,
        max_entries: u32,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<NativeFile>, StorageError>> + Send;
    fn pin(
        &self,
        permit: &P,
        location: &CommittedLocation,
        path: &str,
    ) -> impl Future<Output = Result<Self::Download, StorageError>> + Send;
}
