//! Filesystem effects are derived exclusively from the persisted intent and an
//! immutable control-store decision. Each rename is recognized by object identity;
//! an absent or conflicting object is never interpreted as permission to overwrite.
use super::{
    StorageError, StorageObserver, StoragePoint,
    filesystem::{Directory, Roots},
    manifest::{Change, Manifest, StorageVersion},
};
use crate::{operation::Outcome, participant::ParticipantRecord};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn observe(
    observer: Option<&dyn StorageObserver>,
    point: StoragePoint,
) -> Result<(), StorageError> {
    observer.map_or(Ok(()), |o| o.reached(point))
}
fn envelope(ticket: &ParticipantRecord, manifest: &Manifest) -> Value {
    json!({"format":"openmis.storage-journal/1","operation":ticket.operation_id,"transaction":ticket.transaction_id,"generation_epoch":ticket.generation_epoch,"intent":manifest})
}
fn exact(
    root: &Directory,
    path: &str,
    expected: Option<&StorageVersion>,
) -> Result<(), StorageError> {
    let actual = root.version(path, false, u64::MAX)?;
    match (expected, actual) {
        (None, None) => Ok(()),
        (Some(expected), Some(actual)) if expected.same_metadata(&actual) => Ok(()),
        _ => Err(StorageError::IntegrityIncident),
    }
}
fn check_before(roots: &Roots, manifest: &Manifest) -> Result<(), StorageError> {
    for change in &manifest.changes {
        match change {
            Change::Put { path, before, .. } => exact(&roots.native, path, before.as_ref())?,
            Change::Remove { path, before } => exact(&roots.native, path, Some(before))?,
            Change::Move {
                source,
                target,
                before,
            } => {
                exact(&roots.native, source, Some(before))?;
                exact(&roots.native, target, None)?;
            }
        }
    }
    Ok(())
}
pub(super) fn recoverable_abort(
    roots: &Roots,
    ticket: &ParticipantRecord,
    manifest: &Manifest,
) -> Result<(), StorageError> {
    let directory = roots.state.directory(&ticket.transaction_id, true)?;
    let _lease = directory.lock()?;
    let _paths = roots.leases(&manifest.claims())?;
    if let Some(recorded) = directory.read_json("manifest.json")?
        && recorded != envelope(ticket, manifest)
    {
        return Err(StorageError::IntegrityIncident);
    }
    if let Some(decision) = directory.read_json("decision.json")?
        && decision != json!({"operation":ticket.operation_id,"outcome":"abort"})
    {
        return Err(StorageError::IntegrityIncident);
    }
    check_before(roots, manifest)?;
    let backup = if roots
        .staging
        .version(&ticket.transaction_id, false, u64::MAX)?
        .is_some()
    {
        Some(roots.staging.directory(&ticket.transaction_id, false)?)
    } else {
        None
    };
    for (index, change) in manifest.changes.iter().enumerate() {
        if let Some(backup) = &backup {
            exact(backup, &format!("before-{index}"), None)?;
        }
        match change {
            Change::Put {
                path,
                before,
                artifact,
                after,
            } => {
                if let Some(before) = before {
                    roots.native.require(path, before, true, u64::MAX)?;
                }
                if let Some(staged) = roots.staging.version(&artifact.id, false, u64::MAX)?
                    && !staged.same_metadata(&artifact.version)
                    && !staged.same_metadata(after)
                {
                    return Err(StorageError::IntegrityIncident);
                }
            }
            Change::Move { source, before, .. } => {
                roots.native.require(source, before, true, u64::MAX)?
            }
            Change::Remove { path, before } => {
                roots.native.require(path, before, true, u64::MAX)?
            }
        }
    }
    Ok(())
}

pub(super) fn prepare(
    roots: &Roots,
    ticket: &ParticipantRecord,
    manifest: &Manifest,
    observer: Option<&dyn StorageObserver>,
    guard: impl Fn() -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    guard()?;
    let directory = roots.state.directory(&ticket.transaction_id, true)?;
    let _lease = directory.lock()?;
    let _paths = roots.leases(&manifest.claims())?;
    if directory.read_json("decision.json")?.is_some() {
        return Err(StorageError::Conflict);
    }
    check_before(roots, manifest)?;
    for change in &manifest.changes {
        if let Change::Put {
            artifact, after, ..
        } = change
        {
            // An interrupted preparation may already have applied final metadata.
            let actual = roots
                .staging
                .version(&artifact.id, false, artifact.version.size)?
                .ok_or(StorageError::IntegrityIncident)?;
            if !actual.same_metadata(&artifact.version) && !actual.same_metadata(after) {
                return Err(StorageError::IntegrityIncident);
            }
            roots.staging.set_attributes(&artifact.id, after)?;
        }
    }
    roots.staging.sync()?;
    directory.immutable_json("manifest.json", &envelope(ticket, manifest))?;
    guard()?;
    directory.immutable_json("prepared.json", &json!({"operation":ticket.operation_id}))?;
    observe(observer, StoragePoint::JournalPrepared)
}

fn commit_change(
    roots: &Roots,
    backup: &Directory,
    index: usize,
    change: &Change,
    observer: Option<&dyn StorageObserver>,
    guard: &impl Fn() -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    let saved = format!("before-{index}");
    match change {
        Change::Put {
            path,
            before,
            artifact,
            after,
        } => {
            if let Some(before) = before {
                match backup.version(&saved, false, u64::MAX)? {
                    None => {
                        exact(&roots.native, path, Some(before))?;
                        exact(&roots.staging, &artifact.id, Some(after))?;
                        guard()?;
                        roots.native.move_to(path, backup, &saved)?;
                        observe(observer, StoragePoint::BeforeImageMoved)?;
                    }
                    Some(actual) if actual.same_metadata(before) => {}
                    _ => return Err(StorageError::IntegrityIncident),
                }
            } else if backup.version(&saved, false, u64::MAX)?.is_some() {
                return Err(StorageError::IntegrityIncident);
            }
            match (
                roots.native.version(path, false, u64::MAX)?,
                roots.staging.version(&artifact.id, false, u64::MAX)?,
            ) {
                (None, Some(staged)) if staged.same_metadata(after) => {
                    guard()?;
                    roots.staging.move_to(&artifact.id, &roots.native, path)?;
                    observe(observer, StoragePoint::AfterImagePublished)?;
                }
                (Some(actual), None) if actual.same_metadata(after) => {}
                _ => return Err(StorageError::IntegrityIncident),
            }
        }
        Change::Move {
            source,
            target,
            before,
        } => {
            match (
                roots.native.version(source, false, u64::MAX)?,
                roots.native.version(target, false, u64::MAX)?,
            ) {
                (Some(actual), None) if actual.same_metadata(before) => {
                    guard()?;
                    roots.native.move_to(source, &roots.native, target)?;
                    observe(observer, StoragePoint::AfterImagePublished)?;
                }
                (None, Some(actual)) if actual.same_metadata(before) => {}
                _ => return Err(StorageError::IntegrityIncident),
            }
        }
        Change::Remove { path, before } => {
            match (
                roots.native.version(path, false, u64::MAX)?,
                backup.version(&saved, false, u64::MAX)?,
            ) {
                (Some(actual), None) if actual.same_metadata(before) => {
                    guard()?;
                    roots.native.move_to(path, backup, &saved)?;
                    observe(observer, StoragePoint::BeforeImageMoved)?;
                }
                (None, Some(actual)) if actual.same_metadata(before) => {}
                _ => return Err(StorageError::IntegrityIncident),
            }
        }
    }
    Ok(())
}
fn verify_commit(
    roots: &Roots,
    backup: &Directory,
    manifest: &Manifest,
) -> Result<(), StorageError> {
    for (index, change) in manifest.changes.iter().enumerate() {
        let saved = format!("before-{index}");
        match change {
            Change::Put {
                path,
                before,
                artifact,
                after,
            } => {
                roots.native.require(path, after, true, u64::MAX)?;
                exact(&roots.staging, &artifact.id, None)?;
                if let Some(before) = before {
                    backup.require(&saved, before, true, u64::MAX)?;
                }
            }
            Change::Move {
                source,
                target,
                before,
            } => {
                exact(&roots.native, source, None)?;
                roots.native.require(target, before, true, u64::MAX)?;
            }
            Change::Remove { path, before } => {
                exact(&roots.native, path, None)?;
                backup.require(&saved, before, true, u64::MAX)?;
            }
        }
    }
    Ok(())
}
pub(super) fn resolve(
    roots: &Roots,
    ticket: &ParticipantRecord,
    manifest: &Manifest,
    outcome: Outcome,
    observer: Option<&dyn StorageObserver>,
    guard: impl Fn() -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    guard()?;
    let directory = roots.state.directory(&ticket.transaction_id, true)?;
    let _lease = directory.lock()?;
    let _paths = roots.leases(&manifest.claims())?;
    let expected = envelope(ticket, manifest);
    if outcome == Outcome::Commit {
        if directory.read_json("manifest.json")?.as_ref() != Some(&expected)
            || directory.read_json("prepared.json")?.as_ref()
                != Some(&json!({"operation":ticket.operation_id}))
        {
            return Err(StorageError::IntegrityIncident);
        }
    } else {
        directory.immutable_json("manifest.json", &expected)?;
    }
    let decision = json!({"operation":ticket.operation_id,"outcome":outcome.as_str()});
    directory.immutable_json("decision.json", &decision)?;
    let backup = roots.staging.directory(&ticket.transaction_id, true)?;
    match outcome {
        Outcome::Commit => {
            for (index, change) in manifest.changes.iter().enumerate() {
                commit_change(roots, &backup, index, change, observer, &guard)?;
            }
            verify_commit(roots, &backup, manifest)?;
        }
        Outcome::Abort => {
            check_before(roots, manifest)?;
            // A pre-decision abort may have no prepared journal. Only artifacts
            // durably bound to this intent can be removed, never native contents.
            let mut ids = BTreeSet::new();
            for (index, change) in manifest.changes.iter().enumerate() {
                exact(&backup, &format!("before-{index}"), None)?;
                if let Change::Put { artifact, .. } = change {
                    if !ids.insert(&artifact.id) {
                        return Err(StorageError::IntegrityIncident);
                    }
                    guard()?;
                    roots.staging.remove(&artifact.id, &artifact.version)?;
                    observe(observer, StoragePoint::ArtifactRemoved)?;
                }
            }
            guard()?;
            roots
                .staging
                .remove_empty_directory(&ticket.transaction_id)?;
        }
    }
    guard()?;
    directory.immutable_json("resolved.json", &decision)?;
    observe(observer, StoragePoint::OutcomeRecorded)
}
