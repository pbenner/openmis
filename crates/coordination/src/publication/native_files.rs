//! Bind native layout interpretation to verified, descriptor-anchored read roots.
use super::{
    CommittedFiles, FileSelection, PinnedDownload, Publication, PublicationError, RecordPermit,
};
use crate::storage_participant::{StorageError as PlatformError, manifest::Kind};
use openmis_compatibility::openbis_7_0::storage::{
    CommittedLocation, NativeDownload, NativeFile, NativeFiles, StorageError,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub struct NativeCommittedFiles {
    publication: Publication,
    roots: BTreeMap<String, CommittedFiles>,
}
fn failure(error: PublicationError) -> StorageError {
    match error {
        PublicationError::Invalid => StorageError::InvalidPath,
        PublicationError::Capacity => StorageError::Capacity,
        PublicationError::Verification => StorageError::IdentityMismatch,
        _ => StorageError::Unavailable,
    }
}
impl NativeCommittedFiles {
    /// Pin exactly a previously observed version. Metadata-only observations
    /// additionally bind the stable object key; captured versions carry a digest.
    pub async fn pin_version(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        path: &openmis_domain::files::LogicalPath,
        version: crate::storage_participant::StorageVersion,
        object_key: Option<&str>,
    ) -> Result<PinnedDownload, StorageError> {
        if path.is_root() || (object_key.is_none() && version.digest.is_none()) {
            return Err(StorageError::InvalidPath);
        }
        let physical = location.file(path.as_str().trim_start_matches('/'))?;
        self.root(permit, location)?
            .pin_checked(
                FileSelection {
                    path: physical,
                    version,
                },
                object_key,
            )
            .await
            .map_err(failure)
    }
    pub async fn tree_metadata(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<crate::storage_participant::StorageTree, StorageError> {
        self.root(permit, location)?
            .inspect_tree_metadata(&location.relative_directory, max_entries, max_bytes)
            .await
            .map_err(failure)
    }
    /// Identify one selected entry in an already captured owner tree, without
    /// hashing its bytes again or resolving an unchecked physical path.
    pub async fn object_identity(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        tree: &crate::storage_participant::StorageTree,
        path: &openmis_domain::files::LogicalPath,
    ) -> Result<crate::storage_participant::ObjectIdentity, StorageError> {
        if tree.root() != location.relative_directory {
            return Err(StorageError::IdentityMismatch);
        }
        let physical = if path.is_root() {
            tree.root().to_owned()
        } else {
            format!("{}{}", tree.root(), path.as_str())
        };
        let version = tree
            .entries()
            .get(&physical)
            .ok_or(StorageError::NotFound)?;
        self.root(permit, location)?
            .object_identity(&physical, version)
            .await
            .map_err(failure)
    }
    pub async fn object_identities(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        tree: &crate::storage_participant::StorageTree,
    ) -> Result<BTreeMap<String, crate::storage_participant::ObjectIdentity>, StorageError> {
        if tree.root() != location.relative_directory {
            return Err(StorageError::IdentityMismatch);
        }
        self.root(permit, location)?
            .object_identities(tree)
            .await
            .map_err(failure)
    }
    /// Full version-pinned AFS observation, bound to the permit's installation
    /// and storage scope. The caller must finish that permit before disclosure.
    pub async fn tree(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<crate::storage_participant::StorageTree, StorageError> {
        self.root(permit, location)?
            .inspect_tree(&location.relative_directory, max_entries, max_bytes)
            .await
            .map_err(failure)
    }
    pub fn new(publication: Publication, roots: Vec<CommittedFiles>) -> Result<Self, StorageError> {
        let mut mapped = BTreeMap::new();
        if roots.is_empty() || roots.len() > 256 {
            return Err(StorageError::InvalidConfiguration);
        }
        for root in roots {
            if mapped.insert(root.resource.clone(), root).is_some() {
                return Err(StorageError::InvalidConfiguration);
            }
        }
        Ok(Self {
            publication,
            roots: mapped,
        })
    }
    fn root(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
    ) -> Result<&CommittedFiles, StorageError> {
        let root = self
            .roots
            .get(&location.resource)
            .ok_or(StorageError::Unsupported)?;
        permit
            .check_files(&self.publication, root)
            .map_err(failure)?;
        Ok(root)
    }
}
impl NativeFiles<RecordPermit> for NativeCommittedFiles {
    type Download = PinnedDownload;
    async fn inventory(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        max_entries: u32,
        max_bytes: usize,
    ) -> Result<Vec<NativeFile>, StorageError> {
        let files = self.root(permit, location)?;
        files
            .native_inventory(&location.relative_directory, max_entries, max_bytes)
            .await
            .map_err(failure)
    }
    async fn pin(
        &self,
        permit: &RecordPermit,
        location: &CommittedLocation,
        path: &str,
    ) -> Result<PinnedDownload, StorageError> {
        let files = self.root(permit, location)?;
        let path = location.file(path)?;
        let version = files.inspect(&path).await.map_err(failure)?;
        files
            .pin(FileSelection { path, version })
            .await
            .map_err(failure)
    }
}
impl NativeDownload for PinnedDownload {
    fn len(&self) -> u64 {
        self.len()
    }
    fn sha256(&self) -> Option<&str> {
        self.version().digest.as_deref()
    }
    async fn read_chunk(&mut self, offset: u64, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        self.read_chunk(offset, max_bytes).await.map_err(failure)
    }
}
impl CommittedFiles {
    async fn native_inventory(
        &self,
        path: &str,
        max_entries: u32,
        max_bytes: usize,
    ) -> Result<Vec<NativeFile>, PublicationError> {
        if !(1..=65536).contains(&max_entries) || max_bytes == 0 || max_bytes > 67_108_864 {
            return Err(PublicationError::Invalid);
        }
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let root = self.root.clone();
        let path = path.to_owned();
        let max_file_bytes = self.max_file_bytes;
        tokio::task::spawn_blocking(move || {
            let _budget = budget;
            let mut pending = vec![String::new()];
            let mut files = Vec::new();
            let mut pending_bytes = 0_usize;
            let mut bytes = 0_usize;
            while let Some(relative) = pending.pop() {
                pending_bytes -= relative.len();
                let full = if relative.is_empty() {
                    path.clone()
                } else {
                    format!("{path}/{relative}")
                };
                let version = root
                    .version(&full, false, max_file_bytes)?
                    .ok_or(PlatformError::Unavailable)?;
                let directory = version.kind == Kind::Directory;
                bytes = bytes
                    .checked_add(relative.len() * 6 + 256)
                    .ok_or(PlatformError::Capacity)?;
                if files.len() >= max_entries as usize || bytes > max_bytes {
                    return Err(PlatformError::Capacity);
                }
                let modified = if directory {
                    None
                } else {
                    Some(
                        version
                            .modified_seconds
                            .checked_mul(1_000_000)
                            .and_then(|s| s.checked_add(version.modified_nanos / 1000))
                            .ok_or(PlatformError::UnsupportedLayout)?,
                    )
                };
                let revision = format!(
                    "{:x}",
                    Sha256::digest(
                        serde_json::to_vec(&version).map_err(|_| PlatformError::Invalid)?
                    )
                );
                files.push(NativeFile {
                    path: relative.clone(),
                    directory,
                    size: version.size,
                    modified_unix_micros: modified,
                    revision,
                });
                if directory {
                    let dir = root.read_directory(&full)?;
                    let entries = rustix::fs::Dir::read_from(&*dir.fd)
                        .map_err(|_| PlatformError::Unavailable)?;
                    for entry in entries {
                        let entry = entry.map_err(|_| PlatformError::Unavailable)?;
                        let name = entry
                            .file_name()
                            .to_str()
                            .map_err(|_| PlatformError::UnsupportedLayout)?;
                        if name == "." || name == ".." {
                            continue;
                        }
                        if files.len() + pending.len() >= max_entries as usize {
                            return Err(PlatformError::Capacity);
                        }
                        let next = if relative.is_empty() {
                            name.to_owned()
                        } else {
                            format!("{relative}/{name}")
                        };
                        crate::storage_participant::manifest::path(&next)?;
                        if bytes + pending_bytes + next.len() > max_bytes {
                            return Err(PlatformError::Capacity);
                        }
                        pending_bytes += next.len();
                        pending.push(next);
                    }
                }
            }
            files.sort_by(|a, b| a.path.cmp(&b.path));
            Ok(files)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
        .map_err(Into::into)
    }
}
