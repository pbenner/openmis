//! Immutable manifests of captured native file versions. Availability is checked
//! when reading bytes: a manifest cannot promise survival after a native purge.
use crate::{
    entities::Modification,
    files::{Error, Kind, LogicalPath, Owner, Version, opaque},
};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub owner: Owner,
    pub logical_path: LogicalPath,
    pub file_id: String,
    pub version: Version,
}
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_entries: usize,
    pub max_manifest_bytes: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    id: String,
    owner: Owner,
    label: String,
    created: Modification,
    entries: Vec<SnapshotEntry>,
    total_bytes: u64,
}
impl Snapshot {
    /// The adapter supplies already captured native versions, under the same
    /// publication barrier as the inventory. This constructor does no I/O and
    /// cannot turn a mutable current path into a retained version.
    pub fn new(
        id: String,
        owner: Owner,
        label: String,
        created: Modification,
        entries: Vec<SnapshotEntry>,
        limits: Limits,
    ) -> Result<Self, Error> {
        opaque(&id)?;
        owner.validate()?;
        opaque(&label)?;
        if let Some(actor) = &created.actor_id {
            opaque(actor)?;
        }
        if entries.len() > limits.max_entries {
            return Err(Error::Capacity);
        }
        let mut budget = limits.max_manifest_bytes;
        let mut charge = |size| {
            budget = budget.checked_sub(size).ok_or(Error::Capacity)?;
            Ok::<_, Error>(())
        };
        for value in [&id, &owner.id, &label] {
            charge(value.len())?;
        }
        if let Some(actor) = &created.actor_id {
            charge(actor.len())?;
        }
        let mut paths = BTreeSet::new();
        let mut identities = BTreeSet::new();
        let mut total_bytes = 0u64;
        for entry in &entries {
            charge(std::mem::size_of::<SnapshotEntry>())?;
            if entry.owner != owner {
                return Err(Error::InvalidOwner);
            }
            if entry.logical_path.is_root() {
                return Err(Error::InvalidPath);
            }
            opaque(&entry.file_id)?;
            entry.version.validate(Kind::File)?;
            if !paths.insert(entry.logical_path.clone()) || !identities.insert(&entry.file_id) {
                return Err(Error::Duplicate);
            }
            for value in [
                &entry.owner.id,
                entry.logical_path.as_str(),
                &entry.file_id,
                &entry.version.token,
                &entry.version.storage_reference,
            ] {
                charge(value.len())?;
            }
            total_bytes = total_bytes
                .checked_add(entry.version.size_bytes.ok_or(Error::InvalidVersion)?)
                .ok_or(Error::Capacity)?;
        }
        // Checking ancestors catches /a plus /a/b even with intervening /a-foo.
        for path in &paths {
            let mut parent = path.parent();
            while let Some(p) = parent {
                if paths.contains(&p) {
                    return Err(Error::InvalidPath);
                }
                parent = p.parent();
            }
        }
        Ok(Self {
            id,
            owner,
            label,
            created,
            entries,
            total_bytes,
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn owner(&self) -> &Owner {
        &self.owner
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn created(&self) -> &Modification {
        &self.created
    }
    pub fn entries(&self) -> &[SnapshotEntry] {
        &self.entries
    }
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}
