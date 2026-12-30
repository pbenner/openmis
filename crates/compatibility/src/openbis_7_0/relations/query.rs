use super::{Direction, NativeRelationKey, RelationBrowse};
use crate::openbis_7_0::records::{ReadError, RecordKind};
use openmis_domain::{
    metadata::definitions::EntityKind,
    relations::{Endpoint, RelationInput, RelationKind},
};
use sqlx::{PgConnection, Row};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowData {
    pub key: NativeRelationKey,
    pub edge: RelationInput,
    pub revision: String,
    pub bytes: usize,
}
pub(crate) fn record_kind(kind: EntityKind) -> RecordKind {
    match kind {
        EntityKind::Collection => RecordKind::Collections,
        EntityKind::Object => RecordKind::Objects,
        EntityKind::Dataset => RecordKind::Datasets,
    }
}
fn code(kind: EntityKind) -> i32 {
    match kind {
        EntityKind::Collection => 0,
        EntityKind::Object => 1,
        EntityKind::Dataset => 2,
    }
}
fn entity(code: i32) -> Result<EntityKind, ReadError> {
    match code {
        0 => Ok(EntityKind::Collection),
        1 => Ok(EntityKind::Object),
        2 => Ok(EntityKind::Dataset),
        _ => Err(ReadError::Unavailable),
    }
}
// The pinned native rows contain timezone-dependent JSON timestamps and a
// derived tsvector. Normalize them before hashing the authoritative state.
pub(crate) fn canonical(alias: &str) -> String {
    let fields = [
        "registration_timestamp",
        "modification_timestamp",
        "immutable_data_timestamp",
        "access_timestamp",
        "production_timestamp",
    ];
    let removed = fields.iter().map(|f| format!("-'{f}'")).collect::<String>();
    let normalized = fields
        .iter()
        .map(|f| format!("'{f}',extract(epoch FROM (to_jsonb({alias})->>'{f}')::timestamptz)"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "((to_jsonb({alias})-'tsvector_document'{removed}) || jsonb_build_object({normalized}))"
    )
}
fn sources() -> String {
    let mut branches = Vec::new();
    for (rank, props, owner_column, owners, id, assignments, assignment) in [
        (
            0,
            "experiment_properties",
            "expe_id",
            "experiments_all",
            "perm_id",
            "experiment_type_property_types",
            "etpt_id",
        ),
        (
            1,
            "sample_properties",
            "samp_id",
            "samples_all",
            "perm_id",
            "sample_type_property_types",
            "stpt_id",
        ),
        (
            2,
            "data_set_properties",
            "ds_id",
            "data_all",
            "code",
            "data_set_type_property_types",
            "dstpt_id",
        ),
    ] {
        branches.push(format!("SELECT {rank}::int AS rank,r.id AS k1,0::bigint AS k2,0::bigint AS k3,{rank}::int AS source_kind,o.{id}::text AS source_id,1::int AS target_kind,t.perm_id::text AS target_id,(CASE WHEN pt.is_managed_internally THEN '$'||pt.code ELSE pt.code END)::text AS property_code,{} AS native,octet_length(row_to_json(r)::text)::bigint+octet_length(row_to_json(o)::text)::bigint+octet_length(row_to_json(t)::text)::bigint+octet_length(row_to_json(a)::text)::bigint+octet_length(row_to_json(pt)::text)::bigint AS bytes FROM {props} r JOIN {owners} o ON o.id=r.{owner_column} JOIN samples_all t ON t.id=r.samp_prop_id JOIN {assignments} a ON a.id=r.{assignment} JOIN property_types pt ON pt.id=a.prty_id JOIN data_types dt ON dt.id=pt.daty_id WHERE o.del_id IS NULL AND t.del_id IS NULL AND dt.code='SAMPLE'", format_args!("jsonb_build_array({},{},{},{},{})",canonical("r"),canonical("o"),canonical("t"),canonical("a"),canonical("pt"))));
    }
    for (rank, table, owners, parent, child, id, kind, key) in [
        (
            3,
            "sample_relationships_all",
            "samples_all",
            "sample_id_parent",
            "sample_id_child",
            "perm_id",
            1,
            "r.id AS k1,0::bigint AS k2,0::bigint AS k3",
        ),
        (
            4,
            "data_set_relationships_all",
            "data_all",
            "data_id_parent",
            "data_id_child",
            "code",
            2,
            "r.data_id_parent AS k1,r.data_id_child AS k2,r.relationship_id AS k3",
        ),
    ] {
        branches.push(format!("SELECT {rank}::int AS rank,{key},{kind}::int AS source_kind,o.{id}::text AS source_id,{kind}::int AS target_kind,t.{id}::text AS target_id,NULL::text AS property_code,jsonb_build_array({},{},{}) AS native,octet_length(row_to_json(r)::text)::bigint+octet_length(row_to_json(o)::text)::bigint+octet_length(row_to_json(t)::text)::bigint AS bytes FROM {table} r JOIN {owners} o ON o.id=r.{parent} JOIN {owners} t ON t.id=r.{child} JOIN relationship_types rt ON rt.id=r.relationship_id WHERE r.del_id IS NULL AND o.del_id IS NULL AND t.del_id IS NULL AND rt.code='PARENT_CHILD' AND rt.is_managed_internally",canonical("r"),canonical("o"),canonical("t")));
    }
    branches.join(" UNION ALL ")
}
pub(crate) async fn rows(
    c: &mut PgConnection,
    root: Option<&Endpoint>,
    browse: Option<&RelationBrowse>,
    key: Option<NativeRelationKey>,
    limit: u32,
) -> Result<Vec<RowData>, ReadError> {
    let after = browse
        .and_then(|b| b.after.as_ref())
        .map(|c| c.after.order_key())
        .unwrap_or((-1, 0, 0, 0));
    let exact = key
        .map(NativeRelationKey::order_key)
        .unwrap_or((-1, 0, 0, 0));
    let direction = browse.map_or(Direction::Both, |b| b.direction);
    let sql = format!(
        "SELECT rank,k1,k2,k3,source_kind,source_id,target_kind,target_id,property_code,encode(sha256(convert_to(native::text,'UTF8')),'hex') AS revision,bytes FROM ({}) edges WHERE ($1::int IS NULL OR (($3 AND source_kind=$1 AND source_id=$2) OR ($4 AND target_kind=$1 AND target_id=$2))) AND ($5::int IS NULL OR (CASE WHEN rank<3 THEN 0 ELSE 1 END)=$5) AND (rank,k1,k2,k3)>($6,$7,$8,$9) AND ($10=-1 OR (rank,k1,k2,k3)=($10,$11,$12,$13)) ORDER BY rank,k1,k2,k3 LIMIT $14",
        sources()
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(root.map(|r| code(r.kind)))
        .bind(root.map(|r| r.id.as_str()))
        .bind(direction != Direction::Incoming)
        .bind(direction != Direction::Outgoing)
        .bind(browse.and_then(|b| b.kind).map(|k| match k {
            RelationKind::SemanticReference => 0i32,
            RelationKind::ParentChild => 1,
        }))
        .bind(after.0)
        .bind(after.1)
        .bind(after.2)
        .bind(after.3)
        .bind(exact.0)
        .bind(exact.1)
        .bind(exact.2)
        .bind(exact.3)
        .bind(i64::from(limit))
        .fetch_all(c)
        .await
        .map_err(|_| ReadError::Unavailable)?
        .into_iter()
        .map(|r| {
            let rank: i32 = r.get("rank");
            let first: i64 = r.get("k1");
            let key = match rank {
                0..=2 => NativeRelationKey::Semantic {
                    owner: entity(rank)?,
                    property: first,
                },
                3 => NativeRelationKey::ObjectProvenance(first),
                4 => NativeRelationKey::DatasetProvenance {
                    parent: first,
                    child: r.get("k2"),
                    relationship: r.get("k3"),
                },
                _ => return Err(ReadError::Unavailable),
            };
            Ok(RowData {
                key,
                edge: RelationInput {
                    kind: if rank < 3 {
                        RelationKind::SemanticReference
                    } else {
                        RelationKind::ParentChild
                    },
                    source: Endpoint {
                        kind: entity(r.get("source_kind"))?,
                        id: r.get("source_id"),
                    },
                    target: Endpoint {
                        kind: entity(r.get("target_kind"))?,
                        id: r.get("target_id"),
                    },
                    property_code: r.get("property_code"),
                },
                revision: r.get("revision"),
                bytes: usize::try_from(r.get::<i64, _>("bytes"))
                    .map_err(|_| ReadError::Capacity)?,
            })
        })
        .collect()
}
