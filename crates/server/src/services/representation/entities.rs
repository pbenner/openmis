use super::*;
use openmis_compatibility::openbis_7_0::records::CanonicalRecord;
use openmis_domain::entities::{
    dataset::{ArchivingStatus, Completeness, Storage},
    research::Placement,
};

pub fn entity(record: &CanonicalRecord) -> Result<dto::Entity, RepresentationError> {
    let mut value =
        json!({"id":record.id(),"revision":record.revision(),"properties":{},"lifecycle":"active"});
    let metadata = match record {
        CanonicalRecord::Space(r) => {
            let e = &r.entity;
            value["kind"] = json!("spaces");
            value["code"] = json!(e.code);
            value["description"] = json!(e.description);
            value["placement"] = Value::Null;
            value["created"] =
                attribution(Some(&e.created.actor_id), Some(e.created.at_unix_micros))?;
            json!({"frozen":e.frozen,"frozen_for_projects":e.frozen_for_projects,"frozen_for_objects":e.frozen_for_objects})
        }
        CanonicalRecord::Project(r) => {
            let e = &r.entity;
            value["kind"] = json!("projects");
            value["code"] = json!(e.code);
            value["description"] = json!(e.description);
            value["placement"] = json!({"kind":"space","parent_id":e.space});
            value["created"] =
                attribution(Some(&e.created.actor_id), Some(e.created.at_unix_micros))?;
            value["modified"] =
                attribution(e.modified.actor_id.as_deref(), e.modified.at_unix_micros)?;
            json!({"leader_id":e.leader_id,"version":e.version,"frozen":e.frozen,"frozen_for_collections":e.frozen_for_collections,"frozen_for_objects":e.frozen_for_objects,"space_frozen_for_projects":e.space_frozen_for_projects})
        }
        CanonicalRecord::Collection(r) => {
            let e = &r.entity;
            value["kind"] = json!("collections");
            value["code"] = json!(e.code);
            value["type_code"] = json!(e.type_code);
            value["placement"] = json!({"kind":"project","parent_id":e.project});
            value["properties"] = properties(&e.properties)?;
            if let Some(m) = &e.metadata {
                value["metadata"] = json!(m);
            }
            value["created"] =
                attribution(Some(&e.created.actor_id), Some(e.created.at_unix_micros))?;
            value["modified"] =
                attribution(e.modified.actor_id.as_deref(), e.modified.at_unix_micros)?;
            if e.deletion.deletion_id.is_some() {
                value["lifecycle"] = json!("trashed");
            }
            json!({"deletion_id":e.deletion.deletion_id,"original_deletion":e.deletion.original_deletion,"version":e.version,"public":e.public,"frozen":e.frozen,"frozen_for_objects":e.frozen_for_objects,"frozen_for_datasets":e.frozen_for_datasets,"immutable_data_at":e.immutable_data_at.map(timestamp).transpose()?})
        }
        CanonicalRecord::Object(r) => {
            let e = &r.entity;
            value["kind"] = json!("objects");
            value["code"] = json!(e.code);
            value["type_code"] = json!(e.type_code);
            value["placement"] = match &e.placement {
                Placement::Shared => json!({"kind":"shared"}),
                Placement::Space(id) => json!({"kind":"space","parent_id":id}),
                Placement::Project { id, .. } => json!({"kind":"project","parent_id":id}),
                Placement::Collection { id, .. } => json!({"kind":"collection","parent_id":id}),
            };
            value["properties"] = properties(&e.properties)?;
            if let Some(m) = &e.metadata {
                value["metadata"] = json!(m);
            }
            value["created"] =
                attribution(Some(&e.created.actor_id), Some(e.created.at_unix_micros))?;
            value["modified"] =
                attribution(e.modified.actor_id.as_deref(), e.modified.at_unix_micros)?;
            if e.deletion.deletion_id.is_some() {
                value["lifecycle"] = json!("trashed");
            }
            json!({"identifier":e.identifier,"container":e.container,"deletion_id":e.deletion.deletion_id,"original_deletion":e.deletion.original_deletion,"version":e.version,"frozen":e.frozen,"frozen_for_components":e.frozen_for_components,"frozen_for_children":e.frozen_for_children,"frozen_for_parents":e.frozen_for_parents,"frozen_for_datasets":e.frozen_for_datasets,"immutable_data_at":e.immutable_data_at.map(timestamp).transpose()?})
        }
        CanonicalRecord::Dataset(r) => {
            let e = &r.entity;
            value["kind"] = json!("datasets");
            value["code"] = json!(e.id);
            value["type_code"] = json!(e.type_code);
            value["placement"] = if let Some(id) = &e.owner.object {
                json!({"kind":"object","parent_id":id})
            } else if let Some(id) = &e.owner.collection {
                json!({"kind":"collection","parent_id":id})
            } else {
                Value::Null
            };
            value["properties"] = properties(&e.properties)?;
            if let Some(m) = &e.metadata {
                value["metadata"] = json!(m);
            }
            value["created"] =
                attribution(e.created.actor_id.as_deref(), e.created.at_unix_micros)?;
            value["modified"] =
                attribution(e.modified.actor_id.as_deref(), e.modified.at_unix_micros)?;
            let storage = storage_metadata(&e.storage)?;
            if let Some(status) = storage.get("status") {
                value["lifecycle"] = status.clone();
            }
            if e.deletion.deletion_id.is_some() {
                value["lifecycle"] = json!("trashed");
            }
            json!({"owner":{"object":e.owner.object,"collection":e.owner.collection},"data_store":e.data_store.code,"storage":storage,"afs_data":e.afs_data,"native_valid":e.native_valid,"derived":e.derived,"deletion_id":e.deletion.deletion_id,"original_deletion":e.deletion.original_deletion,"accessed_at":timestamp(e.accessed_at)?,"producer_code":e.producer_code,"produced_at":e.produced_at.map(timestamp).transpose()?,"version":e.version,"frozen":e.frozen,"frozen_for_children":e.frozen_for_children,"frozen_for_parents":e.frozen_for_parents,"frozen_for_components":e.frozen_for_components,"frozen_for_containers":e.frozen_for_containers})
        }
    };
    value["native_metadata"] = json!(metadata.to_string());
    typed(value)
}

/// Public native storage metadata excludes configured physical roots and locators.
pub fn storage_metadata(storage: &Storage) -> Result<Value, RepresentationError> {
    Ok(match storage {
        Storage::Container => json!({"kind":"container"}),
        Storage::Physical(s) => {
            let status = match s.status {
                ArchivingStatus::Available => "available",
                ArchivingStatus::Locked => "locked",
                ArchivingStatus::Archived => "archived",
                ArchivingStatus::UnarchivePending => "unarchive_pending",
                ArchivingStatus::ArchivePending => "archive_pending",
                ArchivingStatus::BackupPending => "backup_pending",
            };
            // Physical locations are service-private filesystem details. The
            // file API exposes authorized relative paths separately.
            json!({"kind":"physical","size":s.size.map(|n|n.to_string()),"status":status,"complete":match s.complete {Completeness::Yes=>"yes",Completeness::No=>"no",Completeness::Unknown=>"unknown"},"locator_type":s.locator_type,"storage_format":s.storage_format,"store_term":s.store_term,"present_in_archive":s.present_in_archive,"storage_confirmation":s.storage_confirmation,"speed_hint":s.speed_hint,"archiving_requested":s.archiving_requested,"unarchiving_requested":s.unarchiving_requested,"h5_folders":s.h5_folders,"h5ar_folders":s.h5ar_folders})
        }
        Storage::Linked(copies) => {
            json!({"kind":"linked","copies":copies.iter().map(|c|Ok(json!({"id":c.id,"location_type":c.location_type,"external_code":c.external_code,"path":c.path,"git_commit_hash":c.git_commit_hash,"git_repository_id":c.git_repository_id,"external_system_code":c.external_system_code,"external_system_label":c.external_system_label,"address":c.address,"address_type":c.address_type,"created":attribution(c.created.actor_id.as_deref(),c.created.at_unix_micros)?}))).collect::<Result<Vec<Value>,RepresentationError>>()?})
        }
    })
}
