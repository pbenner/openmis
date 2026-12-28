//! Native dataset storage metadata. Relative/absolute references are preserved
//! verbatim, never joined to a process directory or fetched by this module.
use super::{MappingError, NativeRecord, properties};
use openmis_domain::{
    authorization::Resource,
    entities::{
        Modification,
        dataset::{
            ArchivingStatus, Completeness, ContentCopy, DataStore, Dataset, Owner, PhysicalStorage,
            Storage,
        },
        research::Deletion,
    },
};
use sqlx::{PgConnection, Row};

pub async fn dataset_in(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<NativeRecord<Dataset>>, MappingError> {
    let row=sqlx::query(r#"SELECT d.*,d.meta_data::text AS metadata,t.code AS type_code,t.is_managed_internally AS internal,ds.code AS store_code,ds.uuid AS store_uuid,
        s.perm_id AS object,s.space_id AS object_space,s.proj_id AS object_project,e.perm_id AS collection,p.space_id AS collection_space,p.id AS collection_project,
        d.pers_id_registerer::text AS actor,d.pers_id_modifier::text AS modifier,d.del_id::text AS deletion,d.orig_del::text AS original_deletion,
        (extract(epoch FROM d.registration_timestamp)*1000000)::bigint AS registered,(extract(epoch FROM d.modification_timestamp)*1000000)::bigint AS modified,(extract(epoch FROM d.production_timestamp)*1000000)::bigint AS produced,(extract(epoch FROM d.access_timestamp)*1000000)::bigint AS accessed,
        encode(sha256(convert_to(jsonb_build_array(to_jsonb(d)-'registration_timestamp'-'modification_timestamp'-'production_timestamp'-'access_timestamp'-'tsvector_document',extract(epoch FROM d.registration_timestamp),extract(epoch FROM d.modification_timestamp),extract(epoch FROM d.production_timestamp),extract(epoch FROM d.access_timestamp),d.xmin::text,t.code,t.is_managed_internally,ds.code,ds.uuid,s.perm_id,s.space_id,s.proj_id,e.perm_id,p.space_id,p.id)::text,'UTF8')),'hex') AS revision
        FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id JOIN data_stores ds ON ds.id=d.dast_id LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id LEFT JOIN projects p ON p.id=e.proj_id WHERE d.code=$1"#)
        .bind(id).fetch_optional(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    let Some(row) = row else { return Ok(None) };
    let key: i64 = row.get("id");
    let code = row
        .get::<Option<String>, _>("code")
        .filter(|s| !s.is_empty())
        .ok_or(MappingError::InvalidNativeRow)?;
    let owner = Owner {
        object: row.get("object"),
        collection: row.get("collection"),
    };
    if owner.object.is_none() && owner.collection.is_none() {
        return Err(MappingError::InvalidNativeRow);
    }
    let object_space: Option<i64> = row.get("object_space");
    let collection_space: Option<i64> = row.get("collection_space");
    let object_project: Option<i64> = row.get("object_project");
    let collection_project: Option<i64> = row.get("collection_project");
    if (object_space.is_some() && collection_space.is_some() && object_space != collection_space)
        || (object_project.is_some()
            && collection_project.is_some()
            && object_project != collection_project)
    {
        return Err(MappingError::InvalidNativeRow);
    }
    let (storage, storage_revision) = storage_in(connection, key, row.get("data_set_kind")).await?;
    let props = properties::read(
        connection,
        properties::Owner::Dataset,
        key,
        row.get("dsty_id"),
    )
    .await?;
    let entity = Dataset {
        id: code,
        type_code: row.get("type_code"),
        owner,
        properties: props.values,
        metadata: row.get("metadata"),
        revision: properties::combine_revision(
            &properties::combine_revision(row.get("revision"), &storage_revision),
            &props.revision,
        ),
        data_store: DataStore {
            code: row.get("store_code"),
            uuid: row.get("store_uuid"),
        },
        storage,
        afs_data: row.get("afs_data"),
        native_valid: row.get("is_valid"),
        derived: row.get("is_derived"),
        deletion: Deletion {
            deletion_id: row.get("deletion"),
            original_deletion: row.get("original_deletion"),
        },
        created: Modification {
            actor_id: row.get("actor"),
            at_unix_micros: Some(row.get("registered")),
        },
        modified: Modification {
            actor_id: row.get("modifier"),
            at_unix_micros: row.get("modified"),
        },
        accessed_at: row.get("accessed"),
        producer_code: row.get("data_producer_code"),
        produced_at: row.get("produced"),
        version: row.get("version"),
        frozen: row.get("frozen"),
        frozen_for_children: row.get("frozen_for_children"),
        frozen_for_parents: row.get("frozen_for_parents"),
        frozen_for_components: row.get("frozen_for_comps"),
        frozen_for_containers: row.get("frozen_for_conts"),
    };
    Ok(Some(NativeRecord {
        technical_id: key,
        scope: Resource {
            space_id: collection_space.or(object_space).map(|v| v.to_string()),
            project_id: collection_project.or(object_project).map(|v| v.to_string()),
            is_internal: row.get("internal"),
        },
        entity,
    }))
}

async fn storage_in(
    connection: &mut PgConnection,
    id: i64,
    kind: &str,
) -> Result<(Storage, String), MappingError> {
    let physical=sqlx::query("SELECT e.*,l.code AS locator,v.code AS format,st.code AS store_term,encode(sha256(convert_to(jsonb_build_array(to_jsonb(e),e.xmin::text,l.code,v.code,st.code)::text,'UTF8')),'hex') AS revision FROM external_data e JOIN locator_types l ON l.id=e.loty_id JOIN controlled_vocabulary_terms v ON v.id=e.cvte_id_stor_fmt LEFT JOIN controlled_vocabulary_terms st ON st.id=e.cvte_id_store WHERE e.id=$1")
        .bind(id).fetch_optional(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    let linked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM link_data WHERE id=$1)")
        .bind(id)
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    match (kind, physical, linked) {
        ("PHYSICAL", Some(row), false) => {
            let status = match row.get::<&str, _>("status") {
                "AVAILABLE" => ArchivingStatus::Available,
                "LOCKED" => ArchivingStatus::Locked,
                "ARCHIVED" => ArchivingStatus::Archived,
                "UNARCHIVE_PENDING" => ArchivingStatus::UnarchivePending,
                "ARCHIVE_PENDING" => ArchivingStatus::ArchivePending,
                "BACKUP_PENDING" => ArchivingStatus::BackupPending,
                _ => return Err(MappingError::UnsupportedValue),
            };
            // Catalog domain boolean_char_or_unknown is exactly T/F/U (not Y/N).
            let complete = match row.get::<&str, _>("is_complete") {
                "T" => Completeness::Yes,
                "F" => Completeness::No,
                "U" => Completeness::Unknown,
                _ => return Err(MappingError::UnsupportedValue),
            };
            Ok((
                Storage::Physical(PhysicalStorage {
                    share_id: row.get("share_id"),
                    location: row.get("location"),
                    size: row.get("size"),
                    status,
                    complete,
                    locator_type: row.get("locator"),
                    storage_format: row.get("format"),
                    store_term: row.get("store_term"),
                    present_in_archive: row.get("present_in_archive"),
                    storage_confirmation: row.get("storage_confirmation"),
                    speed_hint: row.get("speed_hint"),
                    archiving_requested: row.get("archiving_requested"),
                    unarchiving_requested: row.get("unarchiving_requested"),
                    h5_folders: row.get("h5_folders"),
                    h5ar_folders: row.get("h5ar_folders"),
                }),
                row.get("revision"),
            ))
        }
        ("LINK", None, true) => {
            let (copies, revision) = copies_in(connection, id).await?;
            Ok((Storage::Linked(copies), revision))
        }
        ("CONTAINER", None, false) => Ok((Storage::Container, "container".into())),
        _ => Err(MappingError::InvalidNativeRow),
    }
}

async fn copies_in(
    connection: &mut PgConnection,
    id: i64,
) -> Result<(Vec<ContentCopy>, String), MappingError> {
    let budget=sqlx::query("SELECT count(*)::bigint AS n,coalesce(sum(octet_length(row_to_json(c)::text)+octet_length(row_to_json(m)::text)),0)::bigint AS bytes FROM content_copies c JOIN external_data_management_systems m ON m.id=c.edms_id WHERE c.data_id=$1").bind(id).fetch_one(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    if budget.get::<i64, _>("n") > 1024 || budget.get::<i64, _>("bytes") > 8_388_608 {
        return Err(MappingError::InvalidBudget);
    }
    let rows=sqlx::query("SELECT c.*,m.code,m.label,m.address,m.address_type,c.pers_id_registerer::text AS actor,(extract(epoch FROM c.registration_timestamp)*1000000)::bigint AS registered,encode(sha256(convert_to(jsonb_build_array(to_jsonb(c)-'registration_timestamp',extract(epoch FROM c.registration_timestamp),c.xmin::text,to_jsonb(m))::text,'UTF8')),'hex') AS revision FROM content_copies c JOIN external_data_management_systems m ON m.id=c.edms_id WHERE c.data_id=$1 ORDER BY c.id LIMIT 1025")
        .bind(id).fetch_all(connection).await.map_err(|_|MappingError::Unavailable)?;
    if rows.len() as i64 != budget.get::<i64, _>("n") {
        return Err(MappingError::InvalidNativeRow);
    }
    let mut revision = String::new();
    let mut result = Vec::new();
    for row in rows {
        revision = properties::combine_revision(&revision, row.get("revision"));
        result.push(ContentCopy {
            id: row.get::<i64, _>("id").to_string(),
            location_type: row.get("location_type"),
            external_code: row.get("external_code"),
            path: row.get("path"),
            git_commit_hash: row.get("git_commit_hash"),
            git_repository_id: row.get("git_repository_id"),
            external_system_code: row.get("code"),
            external_system_label: row.get("label"),
            address: row.get("address"),
            address_type: row.get("address_type"),
            created: Modification {
                actor_id: row.get("actor"),
                at_unix_micros: Some(row.get("registered")),
            },
        });
    }
    Ok((result, revision))
}
