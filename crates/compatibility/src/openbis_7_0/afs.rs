//! Verified 7.0.0 AFS layout and lifecycle semantics. No deployment roots live
//! here. See fixtures/manifests/openbis-7.0.0-afs-lifecycle.json for binary identity
//! and native observations. Coordinated mutation I/O is a separate capability.
use openmis_domain::files::{Action, Entry, Error, Kind, LogicalPath, State, Target};
pub mod operations;
pub use super::mutations::afs::{
    AfsAccess, AfsIncoming, AfsOwnerObservation, AfsOwnerReader, AfsOwnerVerification,
    AfsOwnerWriter, PlannedAfsOwner, PlannedAfsOwners, UploadOwner,
};

const SNAPSHOTS: &str = ".afs.snapshots";
const TRASH: &str = ".afs.trash";
const CACHE: &str = ".afs";

/// Initial native physical registration only (verified AFS and DSS). Existing locations come
/// from the catalog. IOUtils.getShards uses the first six MD5 hex digits as
/// three path components; MD5 here is solely the native placement convention.
pub fn initial_location(store_uuid: &str, owner: &str) -> Result<String, Error> {
    use md5::{Digest, Md5};
    for component in [store_uuid, owner] {
        if component.is_empty() || component.len() > 255 || component.contains('/') {
            return Err(Error::InvalidPath);
        }
        LogicalPath::parse("/")?.join(component)?;
    }
    let hash = Md5::digest(owner.as_bytes());
    Ok(format!(
        "{store_uuid}/{:02x}/{:02x}/{:02x}/{owner}",
        hash[0], hash[1], hash[2]
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Area {
    Active,
    Trash,
    Snapshot {
        source: LogicalPath,
        native_name: String,
    },
    Reserved,
}

/// Snapshot names are native opaque names. A local-time filename is not a UTC
/// timestamp, an attributed event or a monotonically increasing version number.
pub fn classify(path: &LogicalPath) -> Result<Area, Error> {
    let parts: Vec<_> = path.as_str().trim_start_matches('/').split('/').collect();
    if parts.contains(&CACHE) {
        return Ok(Area::Reserved);
    }
    if let Some(position) = parts.iter().position(|part| *part == SNAPSHOTS) {
        if parts.len() != position + 3 {
            return Ok(Area::Reserved);
        }
        let parent = LogicalPath::parse(&format!("/{}", parts[..position].join("/")))?;
        return Ok(Area::Snapshot {
            source: parent.join(parts[position + 1])?,
            native_name: parts[position + 2].into(),
        });
    }
    if parts.first() == Some(&TRASH) {
        Ok(if parts.len() == 1 {
            Area::Reserved
        } else {
            Area::Trash
        })
    } else {
        Ok(Area::Active)
    }
}

/// Product destinations exclude native bookkeeping areas. The substring check
/// for snapshots is intentional: OperationExecutor uses String.contains in this
/// exact release, including a basename containing the marker as a substring.
pub fn validate_destination(path: &LogicalPath) -> Result<(), Error> {
    if path.is_root()
        || path.as_str().contains(SNAPSHOTS)
        || path.as_str().split('/').any(|p| matches!(p, TRASH | CACHE))
    {
        Err(Error::InvalidPath)
    } else {
        Ok(())
    }
}

pub fn snapshot_directory(source: &LogicalPath) -> Result<LogicalPath, Error> {
    source
        .parent()
        .ok_or(Error::InvalidPath)?
        .join(SNAPSHOTS)?
        .join(source.name().ok_or(Error::InvalidPath)?)
}

pub fn trash_root() -> Result<LogicalPath, Error> {
    LogicalPath::parse(&format!("/{TRASH}"))
}
pub fn trash_path(source: &LogicalPath) -> Result<LogicalPath, Error> {
    LogicalPath::parse(&format!("/{TRASH}{}", source.as_str()))
}
/// Native collision suffixes remain part of the stored name. This strips only
/// the verified trash root and does not invent an earlier basename or parent.
pub fn restore_path(source: &LogicalPath) -> Result<LogicalPath, Error> {
    if classify(source)? != Area::Trash {
        return Err(Error::InvalidState);
    }
    LogicalPath::parse(
        source
            .as_str()
            .strip_prefix(trash_root()?.as_str())
            .ok_or(Error::InvalidPath)?,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryEffect {
    Preserve,
    Relocate,
    CurrentFileOnly,
    CopySubtree,
    Discard,
    AppendCopy,
}
pub fn history_effect(kind: Kind, action: Action) -> Result<HistoryEffect, Error> {
    match (kind, action) {
        (_, Action::Metadata) => Err(Error::Unsupported),
        (Kind::Directory, Action::Replace | Action::Snapshot) => Err(Error::NotFile),
        (_, Action::Replace) => Ok(HistoryEffect::Preserve),
        (_, Action::Move | Action::Trash | Action::Restore) => Ok(HistoryEffect::Relocate),
        (Kind::File, Action::Copy) => Ok(HistoryEffect::CurrentFileOnly),
        (Kind::Directory, Action::Copy) => Ok(HistoryEffect::CopySubtree),
        (_, Action::Purge) => Ok(HistoryEffect::Discard),
        (_, Action::Snapshot) => Ok(HistoryEffect::AppendCopy),
    }
}

/// Pure preconditions/effects, not an authorization or commit result. Metadata
/// edits are handled in the OpenMIS control store, as explicitly selected for
/// this native release; no sidecar or native column is invented for descriptions.
pub fn check_change(
    entry: &Entry,
    expected_revision: &str,
    action: Action,
    target: Option<&Target>,
) -> Result<HistoryEffect, Error> {
    entry.check_change(expected_revision, action, target)?;
    match classify(&entry.path)? {
        Area::Snapshot { .. } => return Err(Error::Immutable),
        Area::Reserved => return Err(Error::Unsupported),
        Area::Active if entry.state != State::Active => return Err(Error::InvalidState),
        Area::Trash if entry.state != State::Trashed => return Err(Error::InvalidState),
        _ => {}
    }
    if let Some(target) = target {
        validate_destination(&target.path)?;
    }
    if matches!(action, Action::Replace | Action::Snapshot) {
        validate_destination(&entry.path)?;
    }
    history_effect(entry.kind, action)
}
