//! Pinned schema-213 organizational mappings. These low-level readers require a
//! caller-owned snapshot; authorization/publication are enforced by the record
//! service, not by accepting an arbitrary client-supplied scope here.
use super::{MappingError, NativeRecord};
use openmis_domain::{
    authorization::Resource,
    entities::{
        Attribution, Modification,
        organization::{Project, Space},
    },
};
use sqlx::{PgConnection, Row, postgres::PgRow};

fn space(row: PgRow) -> Result<NativeRecord<Space>, MappingError> {
    let id: i64 = row.get("id");
    let code: String = row.get("code");
    let entity = Space {
        id: code.clone(),
        code,
        description: row.get("description"),
        revision: row.get("revision"),
        created: Attribution {
            actor_id: row.get("actor"),
            at_unix_micros: row.get("registered"),
        },
        frozen: row.get("frozen"),
        frozen_for_projects: row.get("frozen_for_proj"),
        frozen_for_objects: row.get("frozen_for_samp"),
    };
    entity
        .validate_identity()
        .map_err(|_| MappingError::InvalidNativeRow)?;
    Ok(NativeRecord {
        technical_id: id,
        scope: Resource {
            space_id: Some(id.to_string()),
            project_id: None,
            is_internal: false,
        },
        entity,
    })
}

fn project(row: PgRow) -> Result<NativeRecord<Project>, MappingError> {
    let id: i64 = row.get("id");
    let space_id: i64 = row.get("space_id");
    let entity = Project {
        id: row.get("perm_id"),
        code: row.get("code"),
        space: row.get("space_code"),
        description: row.get("description"),
        revision: row.get("revision"),
        created: Attribution {
            actor_id: row.get("actor"),
            at_unix_micros: row.get("registered"),
        },
        modified: Modification {
            actor_id: row.get("modifier"),
            at_unix_micros: row.get("modified"),
        },
        leader_id: row.get("leader"),
        version: row.get("version"),
        frozen: row.get("frozen"),
        frozen_for_collections: row.get("frozen_for_exp"),
        frozen_for_objects: row.get("frozen_for_samp"),
        space_frozen_for_projects: row.get("space_frozen"),
    };
    entity
        .validate_identity()
        .map_err(|_| MappingError::InvalidNativeRow)?;
    Ok(NativeRecord {
        technical_id: id,
        scope: Resource {
            space_id: Some(space_id.to_string()),
            project_id: Some(id.to_string()),
            is_internal: false,
        },
        entity,
    })
}

// Revisions include every native row field plus tuple identity. The surrounding
// service adds associated-state/publication revisions where required. Normalize
// timestamp rendering explicitly so session time zones cannot alter a revision.
const SPACE_COLUMNS: &str = "SELECT s.*,s.pers_id_registerer::text AS actor,(extract(epoch FROM s.registration_timestamp)*1000000)::bigint AS registered,encode(sha256(convert_to(jsonb_build_array(to_jsonb(s)-'registration_timestamp',extract(epoch FROM s.registration_timestamp),s.xmin::text)::text,'UTF8')),'hex') AS revision FROM spaces s";
const PROJECT_COLUMNS: &str = "SELECT p.*,s.code AS space_code,p.pers_id_registerer::text AS actor,p.pers_id_modifier::text AS modifier,p.pers_id_leader::text AS leader,(extract(epoch FROM p.registration_timestamp)*1000000)::bigint AS registered,(extract(epoch FROM p.modification_timestamp)*1000000)::bigint AS modified,encode(sha256(convert_to(jsonb_build_array(to_jsonb(p)-'registration_timestamp'-'modification_timestamp',extract(epoch FROM p.registration_timestamp),extract(epoch FROM p.modification_timestamp),p.xmin::text,s.code)::text,'UTF8')),'hex') AS revision FROM projects p JOIN spaces s ON s.id=p.space_id";

pub async fn space_in(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<NativeRecord<Space>>, MappingError> {
    // Both fragments are static SQL; client IDs are bound separately.
    let sql = sqlx::AssertSqlSafe(format!("{SPACE_COLUMNS} WHERE s.code=$1"));
    sqlx::query(sql)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(|_| MappingError::Unavailable)?
        .map(space)
        .transpose()
}
pub async fn project_in(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<NativeRecord<Project>>, MappingError> {
    let sql = sqlx::AssertSqlSafe(format!("{PROJECT_COLUMNS} WHERE p.perm_id=$1"));
    sqlx::query(sql)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(|_| MappingError::Unavailable)?
        .map(project)
        .transpose()
}
pub async fn spaces_after(
    connection: &mut PgConnection,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeRecord<Space>>, MappingError> {
    if after < 0 || !(1..=256).contains(&limit) {
        return Err(MappingError::InvalidBudget);
    }
    let sql = sqlx::AssertSqlSafe(format!(
        "{SPACE_COLUMNS} WHERE s.id>$1 ORDER BY s.id LIMIT $2"
    ));
    sqlx::query(sql)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(connection)
        .await
        .map_err(|_| MappingError::Unavailable)?
        .into_iter()
        .map(space)
        .collect()
}
pub async fn projects_after(
    connection: &mut PgConnection,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeRecord<Project>>, MappingError> {
    if after < 0 || !(1..=256).contains(&limit) {
        return Err(MappingError::InvalidBudget);
    }
    let sql = sqlx::AssertSqlSafe(format!(
        "{PROJECT_COLUMNS} WHERE p.id>$1 ORDER BY p.id LIMIT $2"
    ));
    sqlx::query(sql)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(connection)
        .await
        .map_err(|_| MappingError::Unavailable)?
        .into_iter()
        .map(project)
        .collect()
}
