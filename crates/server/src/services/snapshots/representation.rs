use super::*;
use openmis_contracts::Wire;
use openmis_coordination::file_extensions::{SnapshotFile, SnapshotSummary};
use openmis_domain::entities::mutations::RecordClass;

pub(super) fn owner(owner: &Owner) -> Result<OwnerRef, StorageError> {
    Ok(OwnerRef {
        kind: match owner.kind {
            RecordClass::Object => "objects",
            RecordClass::Collection => "collections",
            _ => return Err(StorageError::Unsupported),
        }
        .into(),
        id: owner.id.clone(),
    })
}
pub(super) fn domain_owner(owner: &OwnerRef) -> Result<Owner, StorageError> {
    Ok(Owner {
        kind: match owner.kind.as_str() {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(StorageError::Unavailable),
        },
        id: owner.id.clone(),
    })
}
pub(super) fn snapshot(snapshot: &FileSnapshot) -> Result<dto::Snapshot, StorageError> {
    summary(&SnapshotSummary {
        id: snapshot.manifest.id.clone(),
        owner: snapshot.manifest.owner.clone(),
        label: snapshot.manifest.label.clone(),
        file_count: snapshot.manifest.entries.len() as u64,
        revision: snapshot.revision.clone(),
        actor_id: snapshot.actor_id.clone(),
        at: snapshot.at.clone(),
    })
}
pub(super) fn summary(snapshot: &SnapshotSummary) -> Result<dto::Snapshot, StorageError> {
    dto::Snapshot::from_json(&json!({"id":snapshot.id,"revision":snapshot.revision,"owner":snapshot.owner,"label":snapshot.label,"created":{"actor_id":snapshot.actor_id,"at":snapshot.at},"file_count":snapshot.file_count.to_string()}).to_string()).map_err(|_| StorageError::Unavailable)
}
pub(super) fn entry(entry: &SnapshotFile) -> Result<dto::SnapshotEntry, StorageError> {
    dto::SnapshotEntry::from_json(&json!({"logical_path":entry.logical_path,"file_id":entry.file_id,"file_version":entry.version,"size_bytes":entry.size_bytes.to_string()}).to_string()).map_err(|_| StorageError::Unavailable)
}
