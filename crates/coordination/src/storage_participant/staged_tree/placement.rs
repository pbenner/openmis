use super::*;
use crate::storage_participant::{StorageChange, manifest::Kind};

/// A pre-admission plan, not an authorization or commit proof. Feed both fields
/// to the coordinator's ordered storage participant under the same decision.
pub struct TreePublication {
    pub before: StorageTree,
    pub changes: Vec<StorageChange>,
}
impl StorageParticipant {
    /// Select the first missing ancestor of a new immutable dataset location.
    /// This performs bounded metadata reads only; all file copying must already
    /// have finished. No directory is created outside the eventual decision.
    pub async fn plan_tree_publication(
        &self,
        path: &str,
        content: StagedTree,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<TreePublication, StorageError> {
        let path = manifest::path(path)?;
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        self.blocking(move |inner| {
            let ends: Vec<_> = path
                .match_indices('/')
                .map(|(i, _)| i)
                .chain(std::iter::once(path.len()))
                .collect();
            for (position, end) in ends.iter().enumerate() {
                let prefix = &path[..*end];
                match inner
                    .roots
                    .native
                    .version(prefix, false, inner.settings.max_file_bytes)?
                {
                    Some(version) if version.kind == Kind::Directory => continue,
                    Some(_) => return Err(StorageError::Conflict),
                    None => {}
                }
                let count = ends.len() - position;
                if count > inner.settings.max_changes
                    || content.entries().len() + count - 1 > max_entries
                {
                    return Err(StorageError::Capacity);
                }
                let before = super::super::ordered::capture(
                    &inner.roots.native,
                    prefix,
                    max_entries,
                    max_bytes,
                    inner.settings.max_file_bytes,
                    false,
                )?;
                if !before.entries().is_empty() {
                    return Err(StorageError::Conflict);
                }
                let mut changes = ends[position..ends.len() - 1]
                    .iter()
                    .map(|end| StorageChange::MakeDirectory {
                        path: path[..*end].into(),
                    })
                    .collect::<Vec<_>>();
                changes.push(StorageChange::PutTree { path, content });
                return Ok(TreePublication { before, changes });
            }
            Err(StorageError::Conflict)
        })
        .await
    }
}
