//! Complete private trees, built before native transactions. File bytes are
//! copied with bounded buffers; a single journaled rename publishes the tree.
mod build;
mod cleanup;
mod placement;
use super::{
    AssembledContent, StagedContent, StorageError, StorageParticipant, StorageTree,
    manifest::{self, Artifact},
};
pub(super) use cleanup::discard;
pub use placement::TreePublication;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedTreeEntry {
    pub directory: bool,
    /// Directories contain the sum of all descendant regular-file sizes.
    pub size_bytes: u64,
    pub modified_unix_millis: i64,
    pub sha256: Option<String>,
    /// Signed native pathinfo CRC32, not a cryptographic integrity proof.
    pub crc32: Option<i32>,
}
#[derive(Debug, Clone)]
pub struct StagedTree {
    pub(super) artifact: Artifact,
    pub(super) tree: StorageTree,
    entries: BTreeMap<String, StagedTreeEntry>,
}
impl StagedTree {
    /// Relative paths, including the empty root path. Private staging tokens are
    /// not part of this view and must never become public file identities.
    pub fn entries(&self) -> &BTreeMap<String, StagedTreeEntry> {
        &self.entries
    }
}
impl StorageParticipant {
    /// Copy fresh assembled files into a synced tree, then consume precisely
    /// those temporary inputs. Accepted chunks and reusable staged capabilities
    /// are not inputs to this API. A failed/interrupted build remains private
    /// and is resolved by the existing physically fenced staging cleanup.
    pub async fn stage_assembled_tree(
        &self,
        files: BTreeMap<String, AssembledContent>,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<StagedTree, StorageError> {
        let inputs = files
            .values()
            .map(|content| content.0.clone())
            .collect::<Vec<_>>();
        let tree = self
            .stage_tree(
                files
                    .into_iter()
                    .map(|(path, content)| (path, content.0))
                    .collect(),
                max_entries,
                max_bytes,
            )
            .await?;
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        self.blocking(move |inner| {
            // Validate every exact inode/version before consuming any source.
            for input in &inputs {
                inner.roots.staging.require(
                    &input.0.id,
                    &input.0.version,
                    true,
                    inner.settings.max_file_bytes,
                )?;
            }
            for input in inputs {
                inner.roots.staging.remove(&input.0.id, &input.0.version)?;
            }
            inner.roots.staging.sync()?;
            Ok(tree)
        })
        .await
    }
    pub async fn stage_tree(
        &self,
        files: BTreeMap<String, StagedContent>,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<StagedTree, StorageError> {
        if files.is_empty()
            || !(1..=16_384).contains(&max_entries)
            || !(1..=8_388_608).contains(&max_bytes)
        {
            return Err(StorageError::Invalid);
        }
        self.stage_directory(files, BTreeSet::new(), max_entries, max_bytes)
            .await
    }
    /// Builds a complete mutable directory, including empty directories. All
    /// paths are relative to its private root; publication is a separate step.
    pub async fn stage_directory(
        &self,
        files: BTreeMap<String, StagedContent>,
        explicit_directories: BTreeSet<String>,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<StagedTree, StorageError> {
        if !(1..=16_384).contains(&max_entries)
            || !(256..=8_388_608).contains(&max_bytes)
            || files.len() + explicit_directories.len() + 1 > max_entries
        {
            return Err(StorageError::Capacity);
        }
        let mut directories = BTreeSet::new();
        let mut bytes = 256usize;
        for path in explicit_directories {
            manifest::path(&path)?;
            for end in path
                .match_indices('/')
                .map(|(i, _)| i)
                .chain(std::iter::once(path.len()))
            {
                let directory = &path[..end];
                if files.contains_key(directory) {
                    return Err(StorageError::Invalid);
                }
                if directories.insert(directory.to_owned()) {
                    bytes = bytes
                        .checked_add(directory.len() + 256)
                        .ok_or(StorageError::Capacity)?;
                }
            }
        }
        for (path, file) in &files {
            manifest::path(path)?;
            file.reference()?;
            if file.0.version.size > self.inner.settings.max_file_bytes {
                return Err(StorageError::Capacity);
            }
            bytes = bytes
                .checked_add(path.len() + 256)
                .ok_or(StorageError::Capacity)?;
            for (index, _) in path.match_indices('/') {
                let parent = &path[..index];
                if files.contains_key(parent) {
                    return Err(StorageError::Invalid);
                }
                if directories.insert(parent.to_owned()) {
                    bytes = bytes
                        .checked_add(parent.len() + 256)
                        .ok_or(StorageError::Capacity)?;
                }
            }
            if 1 + files.len() + directories.len() > max_entries || bytes > max_bytes {
                return Err(StorageError::Capacity);
            }
        }
        if 1 + files.len() + directories.len() > max_entries || bytes > max_bytes {
            return Err(StorageError::Capacity);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let token = self.inner.store.storage_token().await?;
        self.blocking(move |inner| {
            build::build(&inner, &token, files, directories, max_entries, max_bytes)
        })
        .await
    }
}
