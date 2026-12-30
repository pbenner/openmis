//! Filesystem object identity is separate from byte versions and journal formats.
//! Birth time prevents an inode reused after deletion from inheriting annotations.
use super::{
    StagedContent, StorageError, StorageParticipant, StorageVersion, filesystem::Directory,
};
use rustix::fs::{self, AtFlags, Mode, OFlags, StatxFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectIdentity {
    filesystem: u64,
    inode: u64,
    directory: bool,
    born_seconds: i64,
    born_nanos: u32,
}
impl ObjectIdentity {
    /// Private control key, scoped additionally by installation and storage resource.
    /// This is not a public file ID or a content checksum.
    pub fn key(&self) -> String {
        let mut digest = Sha256::new();
        digest.update(b"openmis.storage-object/1\0");
        digest.update(self.filesystem.to_be_bytes());
        digest.update(self.inode.to_be_bytes());
        digest.update([u8::from(self.directory)]);
        digest.update(self.born_seconds.to_be_bytes());
        digest.update(self.born_nanos.to_be_bytes());
        format!("{:x}", digest.finalize())
    }
}
impl Directory {
    pub(crate) fn object_identity(
        &self,
        path: &str,
        expected: &StorageVersion,
        max: u64,
    ) -> Result<ObjectIdentity, StorageError> {
        let file = self.file(path, OFlags::RDONLY, Mode::empty())?;
        self.pinned_identity(&file, expected, max)
    }
    /// Identify the same descriptor that will supply a download; reopening its
    /// path here would permit a replacement between identity and byte checks.
    pub(crate) fn pinned_identity(
        &self,
        file: &std::fs::File,
        expected: &StorageVersion,
        max: u64,
    ) -> Result<ObjectIdentity, StorageError> {
        let before = super::filesystem::pinned_version(file, max)?;
        if !before.same_metadata(expected) {
            return Err(StorageError::Conflict);
        }
        let flags = StatxFlags::MNT_ID | StatxFlags::BTIME;
        let stat = fs::statx(file, "", AtFlags::EMPTY_PATH, flags)
            .map_err(|_| StorageError::Unavailable)?;
        if stat.stx_mask & flags.bits() != flags.bits()
            || stat.stx_mnt_id != self.mount
            || stat.stx_btime.tv_nsec >= 1_000_000_000
        {
            return Err(StorageError::UnsupportedLayout);
        }
        if !super::filesystem::pinned_version(file, max)?.same_metadata(&before) {
            return Err(StorageError::Conflict);
        }
        Ok(ObjectIdentity {
            filesystem: before.filesystem,
            inode: before.inode,
            directory: before.is_directory(),
            born_seconds: stat.stx_btime.tv_sec,
            born_nanos: stat.stx_btime.tv_nsec,
        })
    }
}
impl StorageParticipant {
    /// Metadata-only recovery check. Content integrity remains the storage
    /// journal's responsibility; identity verification does not hash bytes again.
    pub async fn inspect_object(&self, path: &str) -> Result<Option<ObjectIdentity>, StorageError> {
        let path = path.to_owned();
        self.blocking(move |inner| {
            let Some(version) =
                inner
                    .roots
                    .native
                    .version(&path, false, inner.settings.max_file_bytes)?
            else {
                return Ok(None);
            };
            inner
                .roots
                .native
                .object_identity(&path, &version, inner.settings.max_file_bytes)
                .map(Some)
        })
        .await
    }
    /// Trusted, metadata-only lookup against a previously captured version.
    pub async fn object_identity(
        &self,
        path: &str,
        expected: &StorageVersion,
    ) -> Result<ObjectIdentity, StorageError> {
        let path = path.to_owned();
        let expected = expected.clone();
        self.blocking(move |inner| {
            inner
                .roots
                .native
                .object_identity(&path, &expected, inner.settings.max_file_bytes)
        })
        .await
    }
    /// Capture the private after-image before admission. POSIX publication renames
    /// this exact object; replacement binds its identity only on completion.
    pub async fn staged_identity(
        &self,
        image: &StagedContent,
    ) -> Result<ObjectIdentity, StorageError> {
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let image = image.clone();
        self.blocking(move |inner| {
            inner.roots.staging.object_identity(
                &image.0.id,
                &image.0.version,
                inner.settings.max_file_bytes,
            )
        })
        .await
    }
}
