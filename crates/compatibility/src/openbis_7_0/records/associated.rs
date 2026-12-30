//! Opaque revisions include native relation rows, independently of owner stamps.
//! These hashes never disclose related IDs or values. Public relation reads still
//! perform their own endpoint authorization and publication checks.
use super::{ReadError, RecordKind, query::Head};
use crate::openbis_7_0::relations::query::canonical;
use sqlx::PgConnection;

const MAX_ROWS: i64 = 65_536;
const MAX_BYTES: i64 = 8_388_608;

fn selection(head: &Head) -> Option<String> {
    let (table, parent, child) = match head.kind {
        RecordKind::Objects => (
            "sample_relationships_all",
            "sample_id_parent",
            "sample_id_child",
        ),
        RecordKind::Datasets => (
            "data_set_relationships_all",
            "data_id_parent",
            "data_id_child",
        ),
        _ => return None,
    };
    // Include all native relationship types and their deletion/annotation state,
    // including container/component edges, rather than only exposed PARENT_CHILD.
    let mut branches = vec![format!(
        "SELECT jsonb_build_array('{table}',{},{}) AS value FROM {table} r JOIN relationship_types t ON t.id=r.relationship_id WHERE r.{parent}=$1 OR r.{child}=$1",
        canonical("r"),
        canonical("t")
    )];
    if head.kind == RecordKind::Objects {
        // Incoming SAMPLE references are owned by another record and cannot be
        // inferred from this object's row version or its own property digest.
        for table in [
            "experiment_properties",
            "sample_properties",
            "data_set_properties",
        ] {
            branches.push(format!(
                "SELECT jsonb_build_array('{table}',{}) AS value FROM {table} r WHERE r.samp_prop_id=$1",
                canonical("r")
            ));
        }
    }
    Some(format!(
        "SELECT value FROM ({}) related LIMIT {}",
        branches.join(" UNION ALL "),
        MAX_ROWS + 1
    ))
}

pub(super) async fn bytes(c: &mut PgConnection, head: &Head) -> Result<usize, ReadError> {
    let Some(selection) = selection(head) else {
        return Ok(0);
    };
    let (count, bytes): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT count(*)::bigint,coalesce(sum(octet_length(value::text)),0)::bigint FROM ({selection}) bounded"
    ))).bind(head.technical_id).fetch_one(c).await.map_err(|_| ReadError::Unavailable)?;
    if count > MAX_ROWS || bytes > MAX_BYTES {
        return Err(ReadError::Capacity);
    }
    usize::try_from(bytes).map_err(|_| ReadError::Capacity)
}

pub(super) async fn revision(
    c: &mut PgConnection,
    head: &Head,
) -> Result<Option<String>, ReadError> {
    let Some(selection) = selection(head) else {
        return Ok(None);
    };
    // PostgreSQL returns only one digest, never related native rows. Recheck
    // bounds here as internal receipt readers can call without a prior sizing.
    let (count, bytes, revision): (i64, i64, String) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT count(*)::bigint,coalesce(sum(bytes),0)::bigint,encode(sha256(convert_to(coalesce(string_agg(digest,'' ORDER BY digest),''),'UTF8')),'hex') FROM (SELECT octet_length(value::text) AS bytes,encode(sha256(convert_to(value::text,'UTF8')),'hex') AS digest FROM ({selection}) bounded) digests"
    ))).bind(head.technical_id).fetch_one(c).await.map_err(|_| ReadError::Unavailable)?;
    if count > MAX_ROWS || bytes > MAX_BYTES {
        return Err(ReadError::Capacity);
    }
    Ok(Some(revision))
}
