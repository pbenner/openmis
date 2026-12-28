//! Native history is appended by schema-213 rewrite rules in the same transaction
//! as the canonical change. Never insert a second, adapter-invented history row.
mod query;
mod rules;
use crate::openbis_7_0::{
    access::AccessDirectory,
    properties::combine_revision,
    records::{
        self, ReadBarrier, ReadError, ReadSettings, RecordKind, query as records_query,
        query_resource, record_resource,
    },
};
use openmis_domain::{
    authorization::{Action, authorize, authorize_definition},
    entities::history::{HistoryChange, HistoryEntry, HistoryValue, NativeHistoryOrigin},
};
pub use rules::verify_in as verify_native_history_rules_in;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryCursor {
    after: (i64, String, i64),
    principal: String,
    kind: RecordKind,
    id: String,
    revision: String,
}
#[derive(Debug, Clone)]
pub struct HistoryBrowse {
    pub after: Option<HistoryCursor>,
    pub limit: u32,
}
impl HistoryBrowse {
    pub fn first(limit: u32) -> Self {
        Self { after: None, limit }
    }
}
#[derive(Debug)]
pub struct HistoryPage {
    pub items: Vec<HistoryEntry>,
    pub next: Option<HistoryCursor>,
    pub revision: String,
}
pub struct HistoryReader<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    settings: ReadSettings,
}
#[derive(PartialEq, Eq)]
struct Snapshot {
    head: Option<records_query::Head>,
    entries: Vec<HistoryEntry>,
}
impl<B: ReadBarrier> HistoryReader<B> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        if !(1..=256).contains(&settings.max_page_size)
            || settings.max_scan < settings.max_page_size
            || settings.max_scan > 65536
            || !(1024..=67_108_864).contains(&settings.max_native_bytes)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            pool,
            access,
            barrier,
            settings,
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
        browse: HistoryBrowse,
    ) -> Result<HistoryPage, ReadError> {
        if [actor, id]
            .iter()
            .any(|s| s.is_empty() || s.len() > 512 || s.contains('\0'))
            || browse.limit == 0
            || browse.limit > self.settings.max_page_size
            || browse
                .after
                .as_ref()
                .is_some_and(|c| c.principal != actor || c.kind != kind || c.id != id)
        {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let before = self.snapshot(actor, now, kind, id).await?;
            // Every relation/property history may refer to a record whose scope
            // changes independently. Query domains cover that visibility as well
            // as the common negative path for missing and hidden roots.
            let mut resources = vec![
                records::ACCESS_RESOURCE.into(),
                records::DEFINITION_RESOURCE.into(),
            ];
            for k in [
                RecordKind::Spaces,
                RecordKind::Projects,
                RecordKind::Collections,
                RecordKind::Objects,
                RecordKind::Datasets,
            ] {
                resources.push(query_resource(k));
            }
            if before.head.is_some() {
                resources.push(record_resource(kind, id));
            }
            let permit = self.barrier.enter(resources).await?;
            let after = self.snapshot(actor, now, kind, id).await?;
            if before != after {
                return Err(ReadError::Unavailable);
            }
            let native = format!(
                "{:x}",
                Sha256::digest(format!("{:?}", after.entries).as_bytes())
            );
            let revision = combine_revision(self.barrier.cursor_revision(&permit), &native);
            self.barrier.finish(permit).await?;
            if after.head.is_none() {
                return Err(ReadError::NotFound);
            }
            if browse
                .after
                .as_ref()
                .is_some_and(|c| c.revision != revision)
            {
                return Err(ReadError::StaleCursor);
            }
            let mut entries: Vec<_> = after
                .entries
                .into_iter()
                .filter(|e| {
                    browse
                        .after
                        .as_ref()
                        .is_none_or(|c| query::key(e) > c.after)
                })
                .collect();
            let more = entries.len() > browse.limit as usize;
            entries.truncate(browse.limit as usize);
            let next = if more {
                Some(HistoryCursor {
                    after: query::key(entries.last().ok_or(ReadError::Unavailable)?),
                    principal: actor.into(),
                    kind,
                    id: id.into(),
                    revision: revision.clone(),
                })
            } else {
                None
            };
            Ok(HistoryPage {
                items: entries,
                next,
                revision,
            })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn snapshot(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
    ) -> Result<Snapshot, ReadError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let context = self
            .access
            .current_in(&mut tx, actor)
            .await
            .map_err(|_| ReadError::Unavailable)?
            .ok_or(ReadError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| ReadError::NotFound)?;
        let head = records_query::head(&mut tx, kind, id)
            .await?
            .filter(|h| authorize(&context, Action::Read, &h.scope, now).is_ok());
        let mut entries = match &head {
            Some(h) => query::rows(&mut tx, kind, h.technical_id, self.settings).await?,
            None => vec![],
        };
        let mut visibility = BTreeMap::new();
        for entry in &mut entries {
            entry.entity_id = id.into();
            let related = match &entry.change {
                HistoryChange::Property {
                    value: HistoryValue::Object(id),
                    ..
                } => Some((RecordKind::Objects, id.clone())),
                HistoryChange::Relationship {
                    native_kind: Some(kind),
                    related_id: Some(id),
                    ..
                } => match kind.as_str() {
                    "SPACE" => Some(RecordKind::Spaces),
                    "PROJECT" => Some(RecordKind::Projects),
                    "EXPERIMENT" => Some(RecordKind::Collections),
                    "SAMPLE" => Some(RecordKind::Objects),
                    "DATA SET" | "DATA_SET" => Some(RecordKind::Datasets),
                    _ => None,
                }
                .map(|kind| (kind, id.clone())),
                _ => None,
            };
            if let Some((kind, id)) = related {
                let key = (kind, id.clone());
                let hidden = if let Some(hidden) = visibility.get(&key) {
                    *hidden
                } else {
                    let hidden =
                        records_query::head(&mut tx, kind, &id)
                            .await?
                            .is_some_and(|target| {
                                authorize(&context, Action::Read, &target.scope, now).is_err()
                            });
                    visibility.insert(key, hidden);
                    hidden
                };
                if hidden {
                    match &mut entry.change {
                        HistoryChange::Property { value, .. } => {
                            *value = HistoryValue::RedactedReference
                        }
                        HistoryChange::Relationship {
                            related_id,
                            annotations_json,
                            redacted,
                            ..
                        } => {
                            *related_id = None;
                            *annotations_json = None;
                            *redacted = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok(Snapshot { head, entries })
    }
}
