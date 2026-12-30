//! Ordered, overlapping effects over complete, version-pinned directory trees.
//! Each committed step is journaled before a later step can reuse its paths.
mod build;
mod tree;
use super::{
    StorageChange, StorageError, StorageParticipant, StorageVersion,
    manifest::{self, Manifest, StorageAdmission},
};
use crate::participant::ParticipantAdmission;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageTree {
    root: String,
    entries: BTreeMap<String, StorageVersion>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ancestors: BTreeMap<String, StorageVersion>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    directory_modified_millis: BTreeMap<String, i64>,
    max_entries: usize,
    max_bytes: usize,
}
impl StorageTree {
    pub(super) fn relocated(&self, root: &str) -> Result<Self, StorageError> {
        manifest::path(root)?;
        if !self.ancestors.is_empty() {
            return Err(StorageError::Invalid);
        }
        let rename = |path: &str| {
            manifest::path(&format!(
                "{root}{}",
                path.strip_prefix(&self.root).ok_or(StorageError::Invalid)?
            ))
        };
        Ok(Self {
            root: root.into(),
            entries: self
                .entries
                .iter()
                .map(|(p, v)| Ok((rename(p)?, v.clone())))
                .collect::<Result<_, StorageError>>()?,
            ancestors: BTreeMap::new(),
            directory_modified_millis: self
                .directory_modified_millis
                .iter()
                .map(|(p, v)| Ok((rename(p)?, *v)))
                .collect::<Result<_, StorageError>>()?,
            max_entries: self.max_entries,
            max_bytes: self.max_bytes,
        })
    }
    pub fn root(&self) -> &str {
        &self.root
    }
    /// Restrict trusted observed/projected facts to a contained owner root.
    /// This does not read storage or confer a public read capability.
    pub fn subtree(&self, root: &str) -> Result<Self, StorageError> {
        manifest::path(root)?;
        if !contains(&self.root, root) || self.entries.get(root).is_none_or(|v| !v.is_directory()) {
            return Err(StorageError::Invalid);
        }
        let mut result = self.clone();
        result.root = root.into();
        for (path, version) in &self.entries {
            if path != root && contains(path, root) {
                result.ancestors.insert(path.clone(), version.clone());
            }
        }
        result.entries.retain(|p, _| contains(root, p));
        result
            .directory_modified_millis
            .retain(|p, _| contains(root, p));
        Ok(result)
    }
    pub fn metadata(&self) -> Self {
        let mut metadata = self.clone();
        for value in metadata.entries.values_mut() {
            *value = value.metadata();
        }
        metadata
    }
    pub fn entries(&self) -> &BTreeMap<String, StorageVersion> {
        &self.entries
    }
    /// Native collision naming needs observed directory time even though
    /// directory identity intentionally ignores mtime during effect recovery.
    pub fn modified_unix_millis(&self, path: &str) -> Option<i64> {
        let version = self.entries.get(path)?;
        if version.kind == super::manifest::Kind::Directory {
            self.directory_modified_millis.get(path).copied()
        } else {
            version
                .modified_seconds
                .checked_mul(1000)?
                .checked_add(version.modified_nanos / 1_000_000)
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TreeIntent {
    pub before: Vec<StorageTree>,
    pub after: Vec<StorageTree>,
}
pub(super) fn contains(parent: &str, child: &str) -> bool {
    child == parent
        || child
            .strip_prefix(parent)
            .is_some_and(|tail| tail.starts_with('/'))
}
impl StorageParticipant {
    /// Trusted inventory capture, before opening publication transactions. The
    /// complete selection is checked again after acquiring the tree reservations.
    /// A missing root is captured as empty only when every ancestor exists. A
    /// subsequent plan may create that root and descendants in its commit decision.
    pub async fn inspect_tree(
        &self,
        root: &str,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<StorageTree, StorageError> {
        let root = manifest::path(root)?;
        self.blocking(move |inner| {
            tree::capture(
                &inner.roots.native,
                &root,
                max_entries,
                max_bytes,
                inner.settings.max_file_bytes,
                true,
            )
        })
        .await
    }
    pub async fn admission_ordered(
        &self,
        trees: Vec<StorageTree>,
        changes: Vec<StorageChange>,
    ) -> Result<ParticipantAdmission, StorageError> {
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        // A complete read-only inventory participates in the same decision when
        // a copy publishes its bytes in another storage participant.
        if changes.len() > self.inner.settings.max_changes {
            return Err(StorageError::Invalid);
        }
        let claims = tree::claims(&trees)?;
        let mut directory_ids = Vec::new();
        for change in &changes {
            if matches!(change, StorageChange::MakeDirectory { .. }) {
                directory_ids.push(self.inner.store.storage_token().await?);
            }
        }
        let (manifest, leases) = self
            .blocking(move |inner| {
                let leases = inner.roots.leases(&claims)?;
                tree::verify(&inner.roots.native, &trees, false).map_err(|error| match error {
                    StorageError::IntegrityIncident => StorageError::Conflict,
                    other => other,
                })?;
                let manifest =
                    build::build(&inner.roots, &inner.settings, trees, changes, directory_ids)?;
                Ok((manifest, leases))
            })
            .await?;
        Ok(ParticipantAdmission {
            resource: self.inner.settings.resource.clone(),
            postgres: None,
            storage: Some(StorageAdmission {
                binding: self.inner.binding.clone(),
                manifest,
                _leases: Arc::new(leases),
            }),
        })
    }
}
impl Manifest {
    pub(crate) fn valid_format(&self) -> bool {
        matches!(
            (
                self.format.as_str(),
                self.ordered.is_some(),
                self.staged_trees.is_empty()
            ),
            ("openmis.storage-intent/1", false, true)
                | ("openmis.storage-intent/2", true, true)
                | ("openmis.storage-intent/3", true, false)
        )
    }
}
pub(crate) use tree::{capture, empty_directory, verify, verify_ancestors};
