use super::*;
use crate::services::files::{ObservedFiles, ResolvedEntry};
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use openmis_coordination::file_extensions::OwnerRef;
use openmis_domain::{entities::mutations::RecordClass, files::LogicalPath};

pub(super) fn owner(owner: &Owner) -> Result<OwnerRef, StorageError> {
    owner.validate().map_err(|_| StorageError::InvalidPath)?;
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
pub(crate) fn entry(
    view: &ObservedFiles,
    entry: &ResolvedEntry,
    parent_id: Option<&str>,
) -> Result<dto::EntityFile, StorageError> {
    entry_in(
        view.tree.as_ref().ok_or(StorageError::Unavailable)?,
        entry,
        parent_id,
    )
}
pub(crate) fn entry_in(
    tree: &openmis_coordination::storage_participant::StorageTree,
    entry: &ResolvedEntry,
    parent_id: Option<&str>,
) -> Result<dto::EntityFile, StorageError> {
    let path =
        LogicalPath::parse(&entry.binding.logical_path).map_err(|_| StorageError::Unavailable)?;
    let state = match classify(&path).map_err(|_| StorageError::Unavailable)? {
        Area::Active => "active",
        Area::Trash => "trashed",
        _ => return Err(StorageError::NotFound),
    };
    let physical = format!("{}{}", tree.root(), path.as_str());
    let modified = tree.modified_unix_millis(&physical);
    let at = modified
        .map(|v| {
            chrono::DateTime::from_timestamp_millis(v)
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .ok_or(StorageError::Unavailable)
        })
        .transpose()?;
    let version = entry.content_version_in(tree)?;
    let mut value = json!({"id":entry.binding.id,"revision":entry.revision,"owner":entry.binding.owner,"parent_id":parent_id,"name":path.name().ok_or(StorageError::NotFound)?,"logical_path":path.as_str(),"kind":if entry.version.is_directory(){"directory"}else{"file"},"version":version,"state":state,"modified":{"actor_id":null,"at":at}});
    if let Some(size) = entry.version.file_size() {
        value["size_bytes"] = json!(size.to_string());
    }
    if let Some(annotation) = &entry.annotation {
        value["description"] = json!(annotation.content.description);
        value["metadata"] = json!(annotation.content.metadata.to_string());
        value["annotation_modified"] = json!({"actor_id":annotation.actor_id,"at":annotation.at});
    }
    dto::EntityFile::from_json(&value.to_string()).map_err(|_| StorageError::Unavailable)
}
