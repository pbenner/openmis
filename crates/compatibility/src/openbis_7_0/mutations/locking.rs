//! Nonblocking locks retained until the coordinator's durable decision. Ordinary
//! writes share definition/access locks; definition edits take exclusive locks.
use super::{MutationError, database_error};
use crate::openbis_7_0::records::{
    RecordKind,
    query::{self, Head},
};
use openmis_domain::{
    authorization::{AccessContext, Action, authorize},
    metadata::definitions::EntityType,
};
use sqlx::PgConnection;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn table(kind: RecordKind) -> &'static str {
    match kind {
        RecordKind::Spaces => "spaces",
        RecordKind::Projects => "projects",
        RecordKind::Collections => "experiments_all",
        RecordKind::Objects => "samples_all",
        RecordKind::Datasets => "data_all",
    }
}
pub(super) async fn definitions(c: &mut PgConnection) -> Result<(), MutationError> {
    sqlx::query("LOCK TABLE sample_types,experiment_types,data_set_types,property_types,data_types,sample_type_property_types,experiment_type_property_types,data_set_type_property_types,controlled_vocabularies,controlled_vocabulary_terms,scripts,semantic_annotations,type_groups,sample_type_type_groups IN SHARE MODE NOWAIT")
        .execute(c).await.map_err(database_error)?;
    Ok(())
}
pub(super) async fn advisory(c: &mut PgConnection, name: &str) -> Result<(), MutationError> {
    let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
        .bind(name)
        .fetch_one(c)
        .await
        .map_err(database_error)?;
    if held {
        Ok(())
    } else {
        Err(MutationError::Busy)
    }
}
pub(super) async fn uniqueness(
    c: &mut PgConnection,
    definition: &EntityType,
) -> Result<(), MutationError> {
    let ids: BTreeSet<_> = definition
        .assignments
        .iter()
        .filter(|a| a.unique)
        .map(|a| a.id)
        .collect();
    for id in ids {
        advisory(c, &format!("openmis:unique:{:?}:{id}", definition.kind)).await?;
    }
    Ok(())
}
pub(super) async fn visible(
    c: &mut PgConnection,
    context: &AccessContext,
    now: i64,
    kind: RecordKind,
    id: &str,
) -> Result<Head, MutationError> {
    let head = query::head(c, kind, id)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .ok_or(MutationError::NotFound)?;
    authorize(context, Action::Read, &head.scope, now).map_err(|_| MutationError::NotFound)?;
    Ok(head)
}
/// Every public identity is checked before row locks, including references. A
/// hidden locked target must produce the same result as a nonexistent target.
pub(super) async fn records(
    c: &mut PgConnection,
    context: &AccessContext,
    now: i64,
    identities: &BTreeSet<(RecordKind, String)>,
    exclusive: &BTreeSet<(RecordKind, String)>,
) -> Result<Vec<Head>, MutationError> {
    if identities.len() > 4096 || !exclusive.is_subset(identities) {
        return Err(MutationError::Invalid);
    }
    let mut heads = Vec::new();
    let mut locks: BTreeMap<RecordKind, BTreeMap<i64, bool>> = BTreeMap::new();
    for (kind, id) in identities {
        let head = visible(c, context, now, *kind, id).await?;
        let writes = exclusive.contains(&(*kind, id.clone()));
        locks
            .entry(*kind)
            .or_default()
            .entry(head.technical_id)
            .and_modify(|held| *held |= writes)
            .or_insert(writes);
        for (parent, id) in [
            (RecordKind::Spaces, &head.scope.space_id),
            (RecordKind::Projects, &head.scope.project_id),
        ] {
            if let Some(id) = id {
                locks
                    .entry(parent)
                    .or_default()
                    .entry(id.parse().map_err(|_| MutationError::Unavailable)?)
                    .or_insert(false);
            }
        }
        heads.push(head);
    }
    for (kind, keys) in locks {
        for writes in [false, true] {
            let selected: Vec<_> = keys
                .iter()
                .filter(|(_, exclusive)| **exclusive == writes)
                .map(|(key, _)| *key)
                .collect();
            lock_keys(c, kind, &selected, writes).await?;
        }
    }
    for head in &heads {
        if visible(c, context, now, head.kind, &head.id).await? != *head {
            return Err(MutationError::Changed);
        }
    }
    Ok(heads)
}

/// References and placement parents are retained with SHARE, allowing unrelated
/// record updates in the same project. Only actual mutation targets need UPDATE.
async fn lock_keys(
    c: &mut PgConnection,
    kind: RecordKind,
    keys: &[i64],
    writes: bool,
) -> Result<(), MutationError> {
    if keys.is_empty() {
        return Ok(());
    }
    let mode = if writes { "UPDATE" } else { "SHARE" };
    let sql = sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {} WHERE id=ANY($1) ORDER BY id FOR {mode} NOWAIT",
        table(kind)
    ));
    let rows: Vec<i64> = sqlx::query_scalar(sql)
        .bind(keys)
        .fetch_all(c)
        .await
        .map_err(database_error)?;
    if rows != keys {
        return Err(MutationError::Changed);
    }
    Ok(())
}
pub(super) async fn changed_parents(
    c: &mut PgConnection,
    parents: &[(RecordKind, i64, String)],
) -> Result<(), MutationError> {
    let mut groups: BTreeMap<RecordKind, BTreeSet<i64>> = BTreeMap::new();
    for (kind, key, _) in parents {
        groups.entry(*kind).or_default().insert(*key);
    }
    for (kind, keys) in groups {
        lock_keys(c, kind, &keys.into_iter().collect::<Vec<_>>(), true).await?;
    }
    Ok(())
}
