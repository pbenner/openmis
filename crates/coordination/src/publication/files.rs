use super::*;
use crate::storage_participant::{
    StorageError, StorageVersion,
    filesystem::{Directory, pinned_version},
    manifest::{Binding, Kind},
};
use rustix::fs::{Mode, OFlags};
use std::{fs::File, os::unix::fs::FileExt, path::PathBuf};

impl From<StorageError> for PublicationError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Invalid | StorageError::UnsafePath | StorageError::UnsupportedLayout => {
                Self::Invalid
            }
            StorageError::Capacity | StorageError::Busy => Self::Capacity,
            StorageError::Conflict | StorageError::IntegrityIncident => Self::Verification,
            _ => Self::Unavailable,
        }
    }
}
pub struct FileReadSettings {
    pub resource: String,
    pub root: PathBuf,
    pub max_file_bytes: u64,
    pub max_open_files: usize,
    pub max_lifetime: Duration,
    pub chunk_deadline: Duration,
}
/// A read-only root capability. It never contains staging/state roots or native
/// write credentials and does not expose a raw writable file descriptor.
pub struct CommittedFiles {
    pub(super) installation: String,
    pub(super) root: Directory,
    pub(super) max_file_bytes: u64,
    pub(super) budget: Arc<tokio::sync::Semaphore>,
    max_lifetime: Duration,
    chunk_deadline: Duration,
    pub(super) resource: String,
}
pub struct FileSelection {
    pub path: String,
    pub version: StorageVersion,
}
struct PinnedFile {
    file: File,
    version: StorageVersion,
    max_file_bytes: u64,
    _budget: tokio::sync::OwnedSemaphorePermit,
    reading: Arc<tokio::sync::Semaphore>,
}
pub struct PinnedDownload {
    inner: Arc<PinnedFile>,
    until: Instant,
    chunk_deadline: Duration,
}
impl CommittedFiles {
    pub async fn open(
        store: ControlStore,
        settings: FileReadSettings,
    ) -> Result<Self, PublicationError> {
        if settings.resource.is_empty()
            || settings.resource.len() > 128
            || !settings.root.is_absolute()
            || !(1..=1_099_511_627_776).contains(&settings.max_file_bytes)
            || !(1..=4096).contains(&settings.max_open_files)
            || settings.max_lifetime.is_zero()
            || settings.max_lifetime > Duration::from_secs(86_400)
            || settings.chunk_deadline.is_zero()
            || settings.chunk_deadline > Duration::from_secs(60)
        {
            return Err(PublicationError::Invalid);
        }
        let binding: serde_json::Value = sqlx::query_scalar(
            "SELECT identity FROM openmis_control.storage_binding WHERE resource=$1",
        )
        .bind(&settings.resource)
        .fetch_optional(&store.pool)
        .await
        .map_err(|_| PublicationError::Unavailable)?
        .ok_or(PublicationError::Invalid)?;
        let binding: Binding =
            serde_json::from_value(binding).map_err(|_| PublicationError::Verification)?;
        let root = tokio::task::spawn_blocking(move || Directory::open_read_root(&settings.root))
            .await
            .map_err(|_| PublicationError::Unavailable)??;
        if root.identity != binding.native {
            return Err(PublicationError::Verification);
        }
        Ok(Self {
            installation: binding.installation,
            resource: settings.resource,
            root,
            max_file_bytes: settings.max_file_bytes,
            budget: Arc::new(tokio::sync::Semaphore::new(settings.max_open_files)),
            max_lifetime: settings.max_lifetime,
            chunk_deadline: settings.chunk_deadline,
        })
    }
    /// Trusted metadata lookup; callers must run it inside a publication read and
    /// enforce native authorization before exposing paths, versions or content.
    pub async fn inspect(&self, path: &str) -> Result<StorageVersion, PublicationError> {
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let root = self.root.clone();
        let path = path.to_owned();
        let max = self.max_file_bytes;
        tokio::task::spawn_blocking(move || {
            let _budget = budget;
            root.version(&path, true, max)?
                .ok_or(StorageError::Unavailable)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
        .map_err(Into::into)
    }
    pub(super) async fn pin(
        &self,
        selection: FileSelection,
    ) -> Result<PinnedDownload, PublicationError> {
        if selection.version.kind != Kind::File || selection.version.digest.is_none() {
            return Err(PublicationError::Invalid);
        }
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let root = self.root.clone();
        let max = self.max_file_bytes;
        let inner = tokio::task::spawn_blocking(move || {
            let file = root.file(&selection.path, OFlags::RDONLY, Mode::empty())?;
            let version = pinned_version(&file, max)?;
            let mount = rustix::fs::statx(
                &file,
                "",
                rustix::fs::AtFlags::EMPTY_PATH,
                rustix::fs::StatxFlags::MNT_ID,
            )
            .map_err(|_| StorageError::Unavailable)?;
            if mount.stx_mnt_id != root.mount || !version.same_metadata(&selection.version) {
                return Err(StorageError::Conflict);
            }
            Ok(PinnedFile {
                file,
                version: selection.version,
                max_file_bytes: max,
                _budget: budget,
                reading: Arc::new(tokio::sync::Semaphore::new(1)),
            })
        })
        .await
        .map_err(|_| PublicationError::Unavailable)??;
        Ok(PinnedDownload {
            inner: Arc::new(inner),
            until: Instant::now() + self.max_lifetime,
            chunk_deadline: self.chunk_deadline,
        })
    }
}
impl PinnedDownload {
    pub fn len(&self) -> u64 {
        self.inner.version.size
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn version(&self) -> &StorageVersion {
        &self.inner.version
    }
    /// Bounded positional chunks support HTTP ranges. The same pinned inode is
    /// used after replacement/unlink; unexpected in-place modification aborts it.
    pub async fn read_chunk(
        &mut self,
        offset: u64,
        max_bytes: usize,
    ) -> Result<Vec<u8>, PublicationError> {
        if !(1..=65_536).contains(&max_bytes) || offset > self.len() {
            return Err(PublicationError::Invalid);
        }
        if Instant::now() >= self.until {
            return Err(PublicationError::Unavailable);
        }
        let lease = self
            .inner
            .reading
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let inner = self.inner.clone();
        let deadline = self.until.min(Instant::now() + self.chunk_deadline);
        tokio::time::timeout_at(deadline, async {
            let bytes = tokio::task::spawn_blocking(move || {
                let _lease = lease;
                if !pinned_version(&inner.file, inner.max_file_bytes)?.same_metadata(&inner.version)
                {
                    return Err(StorageError::Conflict);
                }
                let length = (inner.version.size - offset).min(max_bytes as u64) as usize;
                let mut bytes = vec![0; length];
                if length > 0 {
                    let count = inner
                        .file
                        .read_at(&mut bytes, offset)
                        .map_err(|_| StorageError::Unavailable)?;
                    if count == 0 {
                        return Err(StorageError::Conflict);
                    }
                    bytes.truncate(count);
                }
                if !pinned_version(&inner.file, inner.max_file_bytes)?.same_metadata(&inner.version)
                {
                    return Err(StorageError::Conflict);
                }
                Ok(bytes)
            })
            .await
            .map_err(|_| PublicationError::Unavailable)??;
            if Instant::now() >= deadline {
                return Err(PublicationError::Unavailable);
            }
            Ok(bytes)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
    }
}
