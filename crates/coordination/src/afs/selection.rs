use super::*;
use crate::storage_participant::manifest;
use openmis_compatibility::openbis_7_0::storage::CommittedLocation;

/// A native owner location plus its complete existing tree, or the first absent
/// ancestor under which its initial directories must be published. Private fields
/// keep logical owner roots separate from the broader bootstrap reservation.
pub struct OwnerTree {
    pub(super) resource: Option<String>,
    pub(super) owner_root: String,
    pub(super) tree: StorageTree,
}
impl OwnerTree {
    pub fn existing(tree: StorageTree) -> Result<Self, AfsError> {
        if tree.entries().is_empty() {
            return Err(RuleError::Unavailable.into());
        }
        Ok(Self {
            resource: None,
            owner_root: tree.root().into(),
            tree,
        })
    }
    pub fn location(&self) -> &str {
        &self.owner_root
    }
    pub fn is_absent(&self) -> bool {
        self.tree.entries().is_empty()
    }
    pub fn into_tree(self) -> StorageTree {
        self.tree
    }
    pub async fn capture(
        participant: &StorageParticipant,
        location: &CommittedLocation,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<Self, AfsError> {
        if participant.resource() != location.resource {
            return Err(RuleError::InvalidOwner.into());
        }
        let path = manifest::path(&location.relative_directory)?;
        for end in path
            .match_indices('/')
            .map(|(i, _)| i)
            .chain(std::iter::once(path.len()))
        {
            let prefix = &path[..end];
            match participant.inspect(prefix).await? {
                None => {
                    return Ok(Self {
                        resource: Some(location.resource.clone()),
                        owner_root: path.clone(),
                        tree: participant
                            .inspect_tree(prefix, max_entries, max_bytes)
                            .await?,
                    });
                }
                Some(version) if version.kind != StorageKind::Directory => {
                    return Err(RuleError::NotDirectory.into());
                }
                Some(_) => {}
            }
        }
        Ok(Self {
            resource: Some(location.resource.clone()),
            owner_root: path.clone(),
            tree: participant
                .inspect_tree(&path, max_entries, max_bytes)
                .await?,
        })
    }
    pub(super) fn bootstrap(&self) -> Vec<String> {
        if !self.tree.entries().is_empty() {
            return Vec::new();
        }
        self.owner_root
            .match_indices('/')
            .map(|(i, _)| i)
            .chain(std::iter::once(self.owner_root.len()))
            .filter(|end| *end >= self.tree.root().len())
            .map(|end| self.owner_root[..end].into())
            .collect()
    }
}
