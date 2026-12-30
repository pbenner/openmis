use super::{CanonicalRecord, ReadError, RecordKind};
use crate::openbis_7_0::{
    datasets::dataset_in,
    organization::{project_in, space_in},
    research::{collection_in, object_in},
};
use openmis_domain::authorization::Resource;
use sqlx::{PgConnection, Row, postgres::PgRow};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub kind: RecordKind,
    pub id: String,
    pub technical_id: i64,
    pub scope: Resource,
    pub type_code: Option<String>,
}
pub(super) async fn snapshot(connection: &mut PgConnection) -> Result<(), ReadError> {
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(connection)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    Ok(())
}
fn columns(kind: RecordKind) -> String {
    let (from, id, space, project, internal, type_code) = match kind {
        RecordKind::Spaces => (
            "spaces r",
            "r.code",
            "r.id",
            "NULL::bigint",
            "false",
            "NULL::text",
        ),
        RecordKind::Projects => (
            "projects r",
            "r.perm_id",
            "r.space_id",
            "r.id",
            "false",
            "NULL::text",
        ),
        RecordKind::Collections => (
            "experiments_all r JOIN projects p ON p.id=r.proj_id JOIN experiment_types t ON t.id=r.exty_id",
            "r.perm_id",
            "p.space_id",
            "r.proj_id",
            "t.is_managed_internally",
            "t.code",
        ),
        RecordKind::Objects => (
            "samples_all r JOIN sample_types t ON t.id=r.saty_id",
            "r.perm_id",
            "r.space_id",
            "r.proj_id",
            "t.is_managed_internally",
            "t.code",
        ),
        RecordKind::Datasets => (
            "data_all r JOIN data_set_types t ON t.id=r.dsty_id LEFT JOIN samples_all s ON s.id=r.samp_id LEFT JOIN experiments_all e ON e.id=r.expe_id LEFT JOIN projects p ON p.id=e.proj_id",
            "r.code",
            "coalesce(p.space_id,s.space_id)",
            "coalesce(e.proj_id,s.proj_id)",
            "t.is_managed_internally",
            "t.code",
        ),
    };
    format!(
        "SELECT r.id,{id} AS public_id,({space})::text AS space,({project})::text AS project,{internal} AS internal,{type_code} AS type_code FROM {from}"
    )
}
fn public_column(kind: RecordKind) -> &'static str {
    match kind {
        RecordKind::Spaces | RecordKind::Datasets => "r.code",
        _ => "r.perm_id",
    }
}
fn decode(kind: RecordKind, row: PgRow) -> Result<Head, ReadError> {
    let id: Option<String> = row.get("public_id");
    Ok(Head {
        kind,
        id: id.filter(|s| !s.is_empty()).ok_or(ReadError::Unavailable)?,
        technical_id: row.get("id"),
        scope: Resource {
            space_id: row.get("space"),
            project_id: row.get("project"),
            is_internal: row.get("internal"),
        },
        type_code: row.get("type_code"),
    })
}
pub(crate) async fn head(
    connection: &mut PgConnection,
    kind: RecordKind,
    id: &str,
) -> Result<Option<Head>, ReadError> {
    let sql = format!("{} WHERE {}=$1", columns(kind), public_column(kind));
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(|_| ReadError::Unavailable)?
        .map(|r| decode(kind, r))
        .transpose()
}
pub(super) async fn after(
    connection: &mut PgConnection,
    kind: RecordKind,
    after: i64,
    limit: u32,
) -> Result<Vec<Head>, ReadError> {
    let sql = format!("{} WHERE r.id>$1 ORDER BY r.id LIMIT $2", columns(kind));
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(connection)
        .await
        .map_err(|_| ReadError::Unavailable)?
        .into_iter()
        .map(|r| decode(kind, r))
        .collect()
}
fn table(kind: RecordKind) -> &'static str {
    match kind {
        RecordKind::Spaces => "spaces",
        RecordKind::Projects => "projects",
        RecordKind::Collections => "experiments_all",
        RecordKind::Objects => "samples_all",
        RecordKind::Datasets => "data_all",
    }
}
fn properties(kind: RecordKind) -> Option<(&'static str, &'static str)> {
    match kind {
        RecordKind::Collections => Some(("experiment_properties", "expe_id")),
        RecordKind::Objects => Some(("sample_properties", "samp_id")),
        RecordKind::Datasets => Some(("data_set_properties", "ds_id")),
        _ => None,
    }
}
pub(crate) async fn dependencies(
    connection: &mut PgConnection,
    head: &Head,
) -> Result<Vec<(RecordKind, String)>, ReadError> {
    let mut result = property_dependencies(connection, head).await?;
    result.extend(structural_dependencies(connection, head).await?);
    result.sort();
    result.dedup();
    Ok(result)
}
pub(super) async fn property_dependencies(
    connection: &mut PgConnection,
    head: &Head,
) -> Result<Vec<(RecordKind, String)>, ReadError> {
    let mut result = Vec::new();
    if let Some((table, owner)) = properties(head.kind) {
        let rows:Vec<String>=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT DISTINCT s.perm_id FROM {table} p JOIN samples_all s ON s.id=p.samp_prop_id WHERE p.{owner}=$1 ORDER BY s.perm_id LIMIT 4097")))
            .bind(head.technical_id).fetch_all(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
        if rows.len() > 4096 {
            return Err(ReadError::Capacity);
        }
        result.extend(rows.into_iter().map(|id| (RecordKind::Objects, id)));
    }
    Ok(result)
}
pub(super) async fn structural_dependencies(
    connection: &mut PgConnection,
    head: &Head,
) -> Result<Vec<(RecordKind, String)>, ReadError> {
    let mut result = Vec::new();
    let sql = match head.kind {
        RecordKind::Objects => Some(
            "SELECT c.perm_id AS object,e.perm_id AS collection FROM samples_all s LEFT JOIN samples_all c ON c.id=s.samp_id_part_of LEFT JOIN experiments_all e ON e.id=s.expe_id WHERE s.id=$1",
        ),
        RecordKind::Datasets => Some(
            "SELECT s.perm_id AS object,e.perm_id AS collection FROM data_all d LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id WHERE d.id=$1",
        ),
        _ => None,
    };
    if let Some(sql) = sql {
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(head.technical_id)
            .fetch_one(connection)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        for (kind, column) in [
            (RecordKind::Objects, "object"),
            (RecordKind::Collections, "collection"),
        ] {
            if let Some(id) = row.get::<Option<String>, _>(column) {
                result.push((kind, id));
            }
        }
    }
    result.sort();
    result.dedup();
    Ok(result)
}
pub(crate) async fn native_bytes(
    connection: &mut PgConnection,
    head: &Head,
) -> Result<usize, ReadError> {
    let table = table(head.kind);
    let mut total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT octet_length(row_to_json(r)::text)::bigint FROM {table} r WHERE id=$1"
    )))
    .bind(head.technical_id)
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| ReadError::Unavailable)?;
    if let Some((table, owner)) = properties(head.kind) {
        let bytes:i64=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT coalesce(sum(octet_length(row_to_json(p)::text)),0)::bigint FROM {table} p WHERE {owner}=$1")))
            .bind(head.technical_id).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
        total = total.checked_add(bytes).ok_or(ReadError::Capacity)?;
    }
    if head.kind == RecordKind::Datasets {
        let extra:i64=sqlx::query_scalar("SELECT coalesce((SELECT sum(octet_length(row_to_json(e)::text)) FROM external_data e WHERE e.id=$1),0)::bigint+coalesce((SELECT sum(octet_length(row_to_json(c)::text)+octet_length(row_to_json(m)::text)) FROM content_copies c JOIN external_data_management_systems m ON m.id=c.edms_id WHERE c.data_id=$1),0)::bigint")
            .bind(head.technical_id).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
        total = total.checked_add(extra).ok_or(ReadError::Capacity)?;
    }
    usize::try_from(total)
        .map_err(|_| ReadError::Capacity)?
        .checked_add(super::associated::bytes(connection, head).await?)
        .ok_or(ReadError::Capacity)
}

pub(crate) async fn definition_bytes(
    connection: &mut PgConnection,
    kind: RecordKind,
    code: &str,
) -> Result<usize, ReadError> {
    let (types, assignments, foreign) = match kind {
        RecordKind::Objects => ("sample_types", "sample_type_property_types", "saty_id"),
        RecordKind::Collections => (
            "experiment_types",
            "experiment_type_property_types",
            "exty_id",
        ),
        RecordKind::Datasets => ("data_set_types", "data_set_type_property_types", "dsty_id"),
        _ => return Err(ReadError::Invalid),
    };
    let base:i64=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT octet_length(row_to_json(t)::text)::bigint+coalesce((SELECT octet_length(row_to_json(s)::text)::bigint FROM scripts s WHERE s.id=t.validation_script_id),0) FROM {types} t WHERE t.code=$1")))
        .bind(code).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
    let assignments_sql = format!(
        "SELECT a.* FROM {assignments} a JOIN {types} t ON t.id=a.{foreign} WHERE t.code=$1"
    );
    let bytes:i64=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT coalesce(sum(octet_length(row_to_json(a)::text)+octet_length(row_to_json(p)::text)+coalesce(octet_length(row_to_json(s)::text),0)),0)::bigint FROM ({assignments_sql}) a JOIN property_types p ON p.id=a.prty_id LEFT JOIN scripts s ON s.id=a.script_id")))
        .bind(code).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
    let object_annotations = if kind == RecordKind::Objects {
        " OR n.saty_id IN (SELECT id FROM sample_types WHERE code=$1) OR n.stpt_id IN (SELECT id FROM sample_type_property_types WHERE saty_id IN (SELECT id FROM sample_types WHERE code=$1))"
    } else {
        ""
    };
    let annotations:i64=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT coalesce(sum(octet_length(row_to_json(n)::text)),0)::bigint FROM semantic_annotations n WHERE n.prty_id IN (SELECT prty_id FROM ({assignments_sql}) a){object_annotations}")))
        .bind(code).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
    let groups = if kind == RecordKind::Objects {
        sqlx::query_scalar::<_,i64>("SELECT coalesce(sum(octet_length(row_to_json(g)::text)),0)::bigint FROM type_groups g JOIN sample_type_type_groups a ON a.tg_id=g.id JOIN sample_types t ON t.id=a.saty_id WHERE t.code=$1")
            .bind(code).fetch_one(connection).await.map_err(|_|ReadError::Unavailable)?
    } else {
        0
    };
    let total = [base, bytes, annotations, groups]
        .into_iter()
        .try_fold(0i64, |sum, n| sum.checked_add(n))
        .ok_or(ReadError::Capacity)?;
    usize::try_from(total).map_err(|_| ReadError::Capacity)
}
pub(crate) async fn record(
    connection: &mut PgConnection,
    head: &Head,
) -> Result<CanonicalRecord, ReadError> {
    let record = match head.kind {
        RecordKind::Spaces => space_in(connection, &head.id)
            .await
            .map(|r| r.map(CanonicalRecord::Space)),
        RecordKind::Projects => project_in(connection, &head.id)
            .await
            .map(|r| r.map(CanonicalRecord::Project)),
        RecordKind::Collections => collection_in(connection, &head.id)
            .await
            .map(|r| r.map(CanonicalRecord::Collection)),
        RecordKind::Objects => object_in(connection, &head.id)
            .await
            .map(|r| r.map(CanonicalRecord::Object)),
        RecordKind::Datasets => dataset_in(connection, &head.id)
            .await
            .map(|r| r.map(CanonicalRecord::Dataset)),
    };
    let mut record = record
        .map_err(|e| match e {
            crate::openbis_7_0::MappingError::InvalidBudget => ReadError::Capacity,
            _ => ReadError::Unavailable,
        })?
        .ok_or(ReadError::NotFound)?;
    if let Some(revision) = super::associated::revision(connection, head).await? {
        record.add_revision(&revision);
    }
    Ok(record)
}
