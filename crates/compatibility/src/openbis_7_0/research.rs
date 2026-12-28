//! Schema-213 research records, including shared/component placement and native
//! deletion/freeze state. Queries include soft-deleted rows so lifecycle is never
//! silently lost; the authorized service decides which states a caller may see.
use super::{
    MappingError, NativeRecord,
    properties::{self, Owner},
};
use openmis_domain::{
    authorization::Resource,
    entities::{
        Attribution, Modification,
        research::{Collection, Deletion, Object, Placement},
    },
};
use sqlx::{PgConnection, Row};

pub async fn object_in(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<NativeRecord<Object>>, MappingError> {
    let row=sqlx::query(r#"SELECT s.*,s.meta_data::text AS metadata,t.code AS type_code,t.is_managed_internally AS internal,
        sp.code AS space_code,p.perm_id AS project,p.space_id AS project_space,e.perm_id AS collection,e.proj_id AS collection_project,c.perm_id AS container,
        s.pers_id_registerer::text AS actor,s.pers_id_modifier::text AS modifier,
        (extract(epoch FROM s.registration_timestamp)*1000000)::bigint AS registered,(extract(epoch FROM s.modification_timestamp)*1000000)::bigint AS modified,(extract(epoch FROM s.immutable_data_timestamp)*1000000)::bigint AS immutable,
        s.del_id::text AS deletion,s.orig_del::text AS original_deletion,
        encode(sha256(convert_to(jsonb_build_array(to_jsonb(s)-'registration_timestamp'-'modification_timestamp'-'immutable_data_timestamp'-'tsvector_document',extract(epoch FROM s.registration_timestamp),extract(epoch FROM s.modification_timestamp),extract(epoch FROM s.immutable_data_timestamp),s.xmin::text,sp.code,p.perm_id,e.perm_id,c.perm_id,t.code,t.is_managed_internally)::text,'UTF8')),'hex') AS revision
        FROM samples_all s JOIN sample_types t ON t.id=s.saty_id LEFT JOIN spaces sp ON sp.id=s.space_id LEFT JOIN projects p ON p.id=s.proj_id LEFT JOIN experiments_all e ON e.id=s.expe_id LEFT JOIN samples_all c ON c.id=s.samp_id_part_of WHERE s.perm_id=$1"#)
        .bind(id).fetch_optional(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    let Some(row) = row else { return Ok(None) };
    let key: i64 = row.get("id");
    let space_key: Option<i64> = row.get("space_id");
    let project_key: Option<i64> = row.get("proj_id");
    if project_key.is_some() && row.get::<Option<i64>, _>("project_space") != space_key {
        return Err(MappingError::InvalidNativeRow);
    }
    if row.get::<Option<i64>, _>("expe_id").is_some()
        && row.get::<Option<i64>, _>("collection_project") != project_key
    {
        return Err(MappingError::InvalidNativeRow);
    }
    let placement = match (
        row.get::<Option<String>, _>("space_code"),
        row.get::<Option<String>, _>("project"),
        row.get::<Option<String>, _>("collection"),
    ) {
        (None, None, None) => Placement::Shared,
        (Some(space), None, None) => Placement::Space(space),
        (Some(space), Some(id), None) => Placement::Project { id, space },
        (Some(space), Some(project), Some(id)) => Placement::Collection { id, project, space },
        _ => return Err(MappingError::InvalidNativeRow),
    };
    let props = properties::read(connection, Owner::Object, key, row.get("saty_id")).await?;
    let entity = Object {
        id: row.get("perm_id"),
        code: row.get("code"),
        identifier: row.get("sample_identifier"),
        placement,
        container: row.get("container"),
        type_code: row.get("type_code"),
        properties: props.values,
        metadata: row.get("metadata"),
        revision: properties::combine_revision(row.get("revision"), &props.revision),
        created: Attribution {
            actor_id: row.get("actor"),
            at_unix_micros: row.get("registered"),
        },
        modified: Modification {
            actor_id: row.get("modifier"),
            at_unix_micros: row.get("modified"),
        },
        deletion: Deletion {
            deletion_id: row.get("deletion"),
            original_deletion: row.get("original_deletion"),
        },
        version: row.get("version"),
        frozen: row.get("frozen"),
        frozen_for_components: row.get("frozen_for_comp"),
        frozen_for_children: row.get("frozen_for_children"),
        frozen_for_parents: row.get("frozen_for_parents"),
        frozen_for_datasets: row.get("frozen_for_data"),
        immutable_data_at: row.get("immutable"),
    };
    Ok(Some(NativeRecord {
        technical_id: key,
        scope: Resource {
            space_id: space_key.map(|v| v.to_string()),
            project_id: project_key.map(|v| v.to_string()),
            is_internal: row.get("internal"),
        },
        entity,
    }))
}

pub async fn collection_in(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<NativeRecord<Collection>>, MappingError> {
    let row=sqlx::query(r#"SELECT e.*,e.meta_data::text AS metadata,t.code AS type_code,t.is_managed_internally AS internal,p.perm_id AS project,p.space_id,
        e.pers_id_registerer::text AS actor,e.pers_id_modifier::text AS modifier,
        (extract(epoch FROM e.registration_timestamp)*1000000)::bigint AS registered,(extract(epoch FROM e.modification_timestamp)*1000000)::bigint AS modified,(extract(epoch FROM e.immutable_data_timestamp)*1000000)::bigint AS immutable,
        e.del_id::text AS deletion,e.orig_del::text AS original_deletion,
        encode(sha256(convert_to(jsonb_build_array(to_jsonb(e)-'registration_timestamp'-'modification_timestamp'-'immutable_data_timestamp'-'tsvector_document',extract(epoch FROM e.registration_timestamp),extract(epoch FROM e.modification_timestamp),extract(epoch FROM e.immutable_data_timestamp),e.xmin::text,p.perm_id,p.space_id,t.code,t.is_managed_internally)::text,'UTF8')),'hex') AS revision
        FROM experiments_all e JOIN experiment_types t ON t.id=e.exty_id JOIN projects p ON p.id=e.proj_id WHERE e.perm_id=$1"#)
        .bind(id).fetch_optional(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    let Some(row) = row else { return Ok(None) };
    let key: i64 = row.get("id");
    let props = properties::read(connection, Owner::Collection, key, row.get("exty_id")).await?;
    let entity = Collection {
        id: row.get("perm_id"),
        code: row.get("code"),
        project: row.get("project"),
        type_code: row.get("type_code"),
        properties: props.values,
        metadata: row.get("metadata"),
        revision: properties::combine_revision(row.get("revision"), &props.revision),
        created: Attribution {
            actor_id: row.get("actor"),
            at_unix_micros: row.get("registered"),
        },
        modified: Modification {
            actor_id: row.get("modifier"),
            at_unix_micros: row.get("modified"),
        },
        deletion: Deletion {
            deletion_id: row.get("deletion"),
            original_deletion: row.get("original_deletion"),
        },
        version: row.get("version"),
        public: row.get("is_public"),
        frozen: row.get("frozen"),
        frozen_for_objects: row.get("frozen_for_samp"),
        frozen_for_datasets: row.get("frozen_for_data"),
        immutable_data_at: row.get("immutable"),
    };
    Ok(Some(NativeRecord {
        technical_id: key,
        scope: Resource {
            space_id: Some(row.get::<i64, _>("space_id").to_string()),
            project_id: Some(row.get::<i64, _>("proj_id").to_string()),
            is_internal: row.get("internal"),
        },
        entity,
    }))
}
