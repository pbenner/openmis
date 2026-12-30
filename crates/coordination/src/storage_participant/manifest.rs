use super::{StorageError, StorageSettings, filesystem::Roots};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Component, Path},
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectoryIdentity {
    pub filesystem: u64,
    pub inode: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub resource: String,
    pub installation: String,
    pub native: DirectoryIdentity,
    pub state: DirectoryIdentity,
    pub staging: DirectoryIdentity,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    File,
    Directory,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageVersion {
    pub(crate) kind: Kind,
    pub(crate) filesystem: u64,
    pub(crate) inode: u64,
    pub(crate) size: u64,
    pub(crate) digest: Option<String>,
    pub(crate) uid: u32,
    pub(crate) gid: u32,
    pub(crate) mode: u32,
    pub(crate) modified_seconds: i64,
    pub(crate) modified_nanos: i64,
}
impl StorageVersion {
    /// Metadata observation for listings and conditional resource revisions.
    /// This is not a verified byte image and cannot authorize publication.
    pub fn metadata(&self) -> Self {
        let mut metadata = self.clone();
        metadata.digest = None;
        metadata
    }
    pub fn file_size(&self) -> Option<u64> {
        (self.kind == Kind::File).then_some(self.size)
    }
    pub fn is_directory(&self) -> bool {
        self.kind == Kind::Directory
    }
    pub(crate) fn same_object(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.filesystem == other.filesystem
            && self.inode == other.inode
            && self.size == other.size
            && self.modified_seconds == other.modified_seconds
            && self.modified_nanos == other.modified_nanos
    }
    pub(crate) fn same_metadata(&self, other: &Self) -> bool {
        self.same_object(other)
            && self.uid == other.uid
            && self.gid == other.gid
            && self.mode == other.mode
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Artifact {
    pub id: String,
    pub version: StorageVersion,
}
#[derive(Debug, Clone)]
pub struct StagedContent(pub(crate) Artifact);
#[derive(Debug)]
pub enum StorageChange {
    /// Ordered publication only; the complete private tree is pinned in v3.
    PutTree {
        path: String,
        content: super::StagedTree,
    },
    Put {
        path: String,
        expected: Option<StorageVersion>,
        content: StagedContent,
    },
    MakeDirectory {
        path: String,
    },
    Move {
        source: String,
        target: String,
        expected: StorageVersion,
    },
    Remove {
        path: String,
        expected: StorageVersion,
    },
    RemoveEmptyDirectory {
        path: String,
        expected: StorageVersion,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Put {
        path: String,
        before: Option<StorageVersion>,
        artifact: Artifact,
        after: StorageVersion,
    },
    Move {
        source: String,
        target: String,
        before: StorageVersion,
    },
    Remove {
        path: String,
        before: StorageVersion,
        #[serde(default, skip_serializing_if = "is_false")]
        empty_only: bool,
    },
}
fn is_false(value: &bool) -> bool {
    !value
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub format: String,
    pub binding: Binding,
    pub changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<super::ordered::TreeIntent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub staged_trees: Vec<super::StorageTree>,
}
#[derive(Debug, Clone)]
pub(crate) struct StorageAdmission {
    pub binding: Binding,
    pub manifest: Manifest,
    pub _leases: Arc<Vec<File>>,
}
pub(crate) fn path(value: &str) -> Result<String, StorageError> {
    if value.is_empty()
        || value.len() > 4096
        || value.contains(['\0', '\\'])
        || value.starts_with('/')
        || value.split('/').count() > 64
        || value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.len() > 255)
        || Path::new(value)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(StorageError::UnsafePath);
    }
    Ok(value.into())
}
fn ancestors(value: &str) -> impl Iterator<Item = &str> {
    value
        .match_indices('/')
        .map(move |(index, _)| &value[..index])
}
fn claim(claims: &mut BTreeMap<String, bool>, path: &str) {
    for ancestor in ancestors(path) {
        claims.entry(ancestor.to_owned()).or_insert(false);
    }
    claims.insert(path.to_owned(), true);
}
pub(crate) fn input_claims(
    changes: &[StorageChange],
) -> Result<BTreeMap<String, bool>, StorageError> {
    let mut claims = BTreeMap::new();
    for change in changes {
        match change {
            StorageChange::PutTree { path: target, .. }
            | StorageChange::Put { path: target, .. }
            | StorageChange::MakeDirectory { path: target }
            | StorageChange::Remove { path: target, .. }
            | StorageChange::RemoveEmptyDirectory { path: target, .. } => {
                claim(&mut claims, &path(target)?)
            }
            StorageChange::Move { source, target, .. } => {
                claim(&mut claims, &path(source)?);
                claim(&mut claims, &path(target)?);
            }
        }
    }
    Ok(claims)
}
impl Manifest {
    pub fn claims(&self) -> BTreeMap<String, bool> {
        let mut claims = BTreeMap::new();
        if let Some(ordered) = &self.ordered {
            for tree in &ordered.before {
                claim(&mut claims, tree.root());
            }
            return claims;
        }
        for change in &self.changes {
            let paths = match change {
                Change::Put { path, .. } | Change::Remove { path, .. } => vec![path.as_str()],
                Change::Move { source, target, .. } => vec![source.as_str(), target.as_str()],
            };
            for path in paths {
                claim(&mut claims, path);
            }
        }
        claims
    }
    pub fn build(
        roots: &Roots,
        settings: &StorageSettings,
        input: Vec<StorageChange>,
        mut directory_ids: Vec<String>,
    ) -> Result<Self, StorageError> {
        directory_ids.reverse();
        let mut changes = Vec::new();
        let mut writes = BTreeSet::new();
        let mut created = BTreeSet::new();
        let mut artifacts = BTreeSet::new();
        for item in &input {
            if let StorageChange::MakeDirectory { path: target } = item {
                created.insert(path(target)?);
            }
        }
        for item in input {
            let item = match item {
                StorageChange::PutTree { .. } => return Err(StorageError::Invalid),
                StorageChange::Put {
                    path: target,
                    expected,
                    content,
                } => {
                    let target = path(&target)?;
                    if content.0.version.kind != Kind::File
                        || expected.as_ref().is_some_and(|v| v.kind != Kind::File)
                    {
                        return Err(StorageError::Invalid);
                    }
                    let mut after = content.0.version.clone();
                    if let Some(old) = &expected {
                        after.uid = old.uid;
                        after.gid = old.gid;
                        after.mode = old.mode;
                    }
                    if after.uid != settings.owner_uid {
                        return Err(StorageError::UnsupportedLayout);
                    }
                    Change::Put {
                        path: target,
                        before: expected,
                        artifact: content.0,
                        after,
                    }
                }
                StorageChange::MakeDirectory { path: target } => {
                    let target = path(&target)?;
                    let artifact = roots.stage_directory(
                        &directory_ids.pop().ok_or(StorageError::Invalid)?,
                        settings,
                    )?;
                    Change::Put {
                        path: target,
                        before: None,
                        after: artifact.version.clone(),
                        artifact,
                    }
                }
                StorageChange::Move {
                    source,
                    target,
                    expected,
                } => Change::Move {
                    source: path(&source)?,
                    target: path(&target)?,
                    before: expected,
                },
                StorageChange::Remove {
                    path: target,
                    expected,
                } => Change::Remove {
                    path: path(&target)?,
                    before: expected,
                    empty_only: false,
                },
                StorageChange::RemoveEmptyDirectory {
                    path: target,
                    expected,
                } => {
                    let target = path(&target)?;
                    if expected.kind != Kind::Directory {
                        return Err(StorageError::Invalid);
                    }
                    super::ordered::empty_directory(&roots.native, &target)?;
                    Change::Remove {
                        path: target,
                        before: expected,
                        empty_only: true,
                    }
                }
            };
            match &item {
                Change::Put {
                    path,
                    before,
                    artifact,
                    ..
                } => {
                    if !writes.insert(path.clone()) || !artifacts.insert(artifact.id.clone()) {
                        return Err(StorageError::Invalid);
                    }
                    roots.staging.require(
                        &artifact.id,
                        &artifact.version,
                        false,
                        settings.max_file_bytes,
                    )?;
                    check_before(roots, path, before.as_ref(), &created, settings)?;
                }
                Change::Move {
                    source,
                    target,
                    before,
                } => {
                    if !writes.insert(source.clone()) || !writes.insert(target.clone()) {
                        return Err(StorageError::Invalid);
                    }
                    check_before(roots, source, Some(before), &created, settings)?;
                    check_before(roots, target, None, &created, settings)?;
                }
                Change::Remove { path, before, .. } => {
                    if !writes.insert(path.clone()) {
                        return Err(StorageError::Invalid);
                    }
                    check_before(roots, path, Some(before), &created, settings)?;
                }
            }
            changes.push(item);
        }
        for written in &writes {
            for parent in ancestors(written) {
                if writes.contains(parent) && !created.contains(parent) {
                    return Err(StorageError::Invalid);
                }
            }
        }
        // Only a newly staged directory may contain other changes in this batch.
        // Parent publication precedes descendants; all other effects are disjoint.
        changes.sort_by_key(|c| match c {
            Change::Put { path, .. } | Change::Remove { path, .. } => {
                (path.split('/').count(), path.clone())
            }
            Change::Move { source, .. } => (source.split('/').count(), source.clone()),
        });
        Ok(Self {
            format: "openmis.storage-intent/1".into(),
            binding: roots.binding(&settings.resource, &settings.installation),
            changes,
            ordered: None,
            staged_trees: Vec::new(),
        })
    }
}
fn check_before(
    roots: &Roots,
    path: &str,
    expected: Option<&StorageVersion>,
    created: &BTreeSet<String>,
    settings: &StorageSettings,
) -> Result<(), StorageError> {
    // Every missing ancestor must be explicitly created in this batch. An
    // unplanned missing parent cannot be discovered after acceptance/COMMIT.
    let mut beneath_new = false;
    for parent in ancestors(path) {
        if created.contains(parent) {
            beneath_new = true;
            continue;
        }
        if beneath_new {
            return Err(StorageError::Conflict);
        }
        if roots
            .native
            .version(parent, false, settings.max_file_bytes)?
            .is_none_or(|v| v.kind != Kind::Directory)
        {
            return Err(StorageError::Conflict);
        }
    }
    if ancestors(path).any(|p| created.contains(p)) {
        return if expected.is_none() {
            Ok(())
        } else {
            Err(StorageError::Conflict)
        };
    }
    let actual = roots.native.version(path, false, settings.max_file_bytes)?;
    match (expected, actual) {
        (None, None) => Ok(()),
        (Some(expected), Some(actual)) if expected.same_metadata(&actual) => Ok(()),
        _ => Err(StorageError::Conflict),
    }
}
