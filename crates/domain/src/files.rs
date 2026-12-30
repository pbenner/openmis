//! File invariants without filesystem, database or transport assumptions.
//! Native layout, history effects and access checks belong to the adapter.
mod path;
use crate::entities::{Modification, mutations::RecordClass};
pub use path::LogicalPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidIdentity,
    InvalidOwner,
    InvalidPath,
    InvalidVersion,
    InvalidState,
    InvalidTarget,
    Immutable,
    Unavailable,
    StaleRevision,
    AlreadyExists,
    NotFile,
    NotDirectory,
    Cycle,
    Duplicate,
    Capacity,
    Unsupported,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "File rule: {self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub kind: RecordClass,
    pub id: String,
}
impl Owner {
    pub fn validate(&self) -> Result<(), Error> {
        opaque(&self.id).map_err(|_| Error::InvalidOwner)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageClass {
    MutableEntity,
    RegisteredDataset,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Active,
    Trashed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
}

/// A version is an opaque adapter observation, never an incrementing counter.
/// The private storage reference must never be serialized into public responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub token: String,
    pub storage_reference: String,
    pub size_bytes: Option<u64>,
}
impl Version {
    pub fn validate(&self, kind: Kind) -> Result<(), Error> {
        if opaque(&self.token).is_err()
            || self.storage_reference.is_empty()
            || self.storage_reference.contains('\0')
            || (kind == Kind::File && self.size_bytes.is_none())
            || (kind == Kind::Directory && self.size_bytes.is_some())
        {
            Err(Error::InvalidVersion)
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub revision: String,
    pub owner: Owner,
    pub path: LogicalPath,
    pub kind: Kind,
    pub storage_class: StorageClass,
    pub state: State,
    pub availability: Availability,
    pub version: Version,
    pub modified: Modification,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Metadata,
    Replace,
    Move,
    Copy,
    Trash,
    Restore,
    Purge,
    Snapshot,
}

/// Destination facts must come from the same authorized, locked native view as
/// the source. Caller-provided absence or parent facts are not authoritative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub owner: Owner,
    pub path: LogicalPath,
    pub exists: bool,
    pub parent_available: bool,
    pub parent_is_directory: bool,
}
impl Target {
    pub fn validate(&self) -> Result<(), Error> {
        self.owner.validate()?;
        if self.path.is_root() {
            return Err(Error::InvalidTarget);
        }
        if self.exists {
            return Err(Error::AlreadyExists);
        }
        if !self.parent_available {
            return Err(Error::Unavailable);
        }
        if !self.parent_is_directory {
            return Err(Error::NotDirectory);
        }
        Ok(())
    }
}
impl Entry {
    pub fn validate(&self) -> Result<(), Error> {
        opaque(&self.id)?;
        opaque(&self.revision)?;
        self.owner.validate()?;
        self.version.validate(self.kind)?;
        if self.path.is_root() && self.kind != Kind::Directory {
            return Err(Error::InvalidPath);
        }
        if let Some(actor) = &self.modified.actor_id {
            opaque(actor)?;
        }
        Ok(())
    }

    /// Common product rules only. The versioned adapter must additionally check
    /// native state, reserved paths, owner rights, history and storage participants.
    /// A successful result grants no publication or filesystem capability.
    pub fn check_change(
        &self,
        expected_revision: &str,
        action: Action,
        target: Option<&Target>,
    ) -> Result<(), Error> {
        self.validate()?;
        if self.storage_class == StorageClass::RegisteredDataset {
            return Err(Error::Immutable);
        }
        if self.revision != expected_revision {
            return Err(Error::StaleRevision);
        }
        if self.availability != Availability::Available {
            return Err(Error::Unavailable);
        }
        if self.path.is_root() {
            return Err(Error::InvalidTarget);
        }
        if (action == Action::Restore && self.state != State::Trashed)
            || (self.state == State::Trashed && !matches!(action, Action::Restore | Action::Purge))
        {
            return Err(Error::InvalidState);
        }
        if action == Action::Replace && self.kind != Kind::File {
            return Err(Error::NotFile);
        }
        if matches!(action, Action::Move | Action::Copy | Action::Restore) {
            let target = target.ok_or(Error::InvalidTarget)?;
            if self.owner == target.owner && self.path.contains(&target.path) {
                return Err(Error::Cycle);
            }
            target.validate()?;
        } else if target.is_some() {
            return Err(Error::InvalidTarget);
        }
        Ok(())
    }
}

pub(crate) fn opaque(value: &str) -> Result<(), Error> {
    // Public identity budget; revision tokens are opaque and share that bound.
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        Err(Error::InvalidIdentity)
    } else {
        Ok(())
    }
}
