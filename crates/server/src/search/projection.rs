//! Index orchestration and canonical candidate checks. Native reads are bounded,
//! read-only and publication-protected; only completed events update the index.
mod reader;
use super::wire;
use crate::services::representation;
use openmis_compatibility::openbis_7_0::records::{
    CanonicalRecord, ReadError, RecordKind,
    index::{IndexSource, Scan},
};
use openmis_coordination::{
    control::ControlStore,
    publication::Publication,
    search::{Batch, Document, Lease, Pending, SearchError},
};
use openmis_domain::search::Schema;
pub use reader::{ProjectionReader, SearchPage};
use std::collections::BTreeSet;

pub struct ProjectionWorker {
    control: ControlStore,
    source: IndexSource<Publication>,
    batch_size: u16,
    lease_seconds: u32,
}
impl ProjectionWorker {
    pub fn new(
        control: ControlStore,
        source: IndexSource<Publication>,
        batch_size: u16,
        lease_seconds: u32,
    ) -> Result<Self, SearchError> {
        if !(1..=256).contains(&batch_size) || !(1..=300).contains(&lease_seconds) {
            return Err(SearchError::Invalid);
        }
        Ok(Self {
            control,
            source,
            batch_size,
            lease_seconds,
        })
    }
    /// Performs one bounded unit of work. Crashed/expired claims can be resumed
    /// from the durable scan checkpoint; no full installation is buffered.
    pub async fn tick(&self) -> Result<(), SearchError> {
        let mut lease = self.control.search_claim(self.lease_seconds).await?;
        let result = self.advance(&mut lease).await;
        let release = self.control.search_release(lease).await;
        result.and(release)?;
        self.control.search_collect_retired(self.batch_size).await?;
        Ok(())
    }
    async fn advance(&self, lease: &mut Lease) -> Result<(), SearchError> {
        let pending = self.control.search_pending(lease, 256).await?;
        if lease.scan_complete && pending.is_empty() {
            return Ok(());
        }
        let (changes, pending) = projection_batch(&pending, usize::from(self.batch_size));
        let acknowledged = pending
            .iter()
            .map(|p| p.operation.clone())
            .collect::<Vec<_>>();
        if matches!(changes, Changes::Rebuild) {
            self.control.search_restart(lease, &acknowledged).await?;
        }
        let schema = self.source.schema().await.map_err(native_error)?;
        if !lease.scan_complete {
            let after: Option<Scan> = lease
                .checkpoint
                .clone()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| SearchError::Unavailable)?;
            let page = self
                .source
                .page(after.as_ref(), self.batch_size)
                .await
                .map_err(native_error)?;
            let documents = page
                .records
                .iter()
                .map(document)
                .collect::<Result<Vec<_>, _>>()?;
            let checkpoint = page
                .next
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| SearchError::Unavailable)?;
            return self
                .control
                .search_apply(
                    lease,
                    Batch {
                        upserts: &documents,
                        deletes: &[],
                        acknowledged: &[],
                        checkpoint: checkpoint.as_ref(),
                        scan_complete: checkpoint.is_none(),
                        schema: &schema,
                    },
                    self.lease_seconds,
                )
                .await;
        }
        let Changes::Records(ids) = changes else {
            return Err(SearchError::Unavailable);
        };
        let ids = ids.into_iter().collect::<Vec<_>>();
        let records = self.source.records(&ids).await.map_err(native_error)?;
        let mut documents = Vec::new();
        let mut deletes = Vec::new();
        for ((kind, id), record) in ids.into_iter().zip(records) {
            match record {
                Some(record) => documents.push(document(&record)?),
                None => deletes.push((kind.name().into(), id)),
            }
        }
        if acknowledged.is_empty() {
            return Ok(());
        }
        self.control
            .search_apply(
                lease,
                Batch {
                    upserts: &documents,
                    deletes: &deletes,
                    acknowledged: &acknowledged,
                    checkpoint: None,
                    scan_complete: true,
                    schema: &schema,
                },
                self.lease_seconds,
            )
            .await
    }
}
fn document(record: &CanonicalRecord) -> Result<Document, SearchError> {
    let value = representation::entity(record).map_err(|_| SearchError::Unavailable)?;
    Ok(Document {
        record: wire::record(&value).map_err(|_| SearchError::Unavailable)?,
        source_revision: record.revision().into(),
    })
}
fn native_error(error: ReadError) -> SearchError {
    match error {
        ReadError::Capacity => SearchError::Capacity,
        ReadError::Invalid => SearchError::Invalid,
        _ => SearchError::Unavailable,
    }
}
pub(super) fn kind(name: &str) -> Result<RecordKind, SearchError> {
    Ok(match name {
        "spaces" => RecordKind::Spaces,
        "projects" => RecordKind::Projects,
        "collections" => RecordKind::Collections,
        "objects" => RecordKind::Objects,
        "datasets" => RecordKind::Datasets,
        _ => return Err(SearchError::Invalid),
    })
}
#[derive(Debug, PartialEq, Eq)]
enum Changes {
    Rebuild,
    Records(BTreeSet<(RecordKind, String)>),
}
// Keep whole operations together. A backlog can span many batches without
// invalidating the generation. Only acknowledge the prefix applied this tick.
fn projection_batch(events: &[Pending], limit: usize) -> (Changes, &[Pending]) {
    let mut ids = BTreeSet::new();
    for (index, event) in events.iter().enumerate() {
        let Changes::Records(next) = changes(event) else {
            return (Changes::Rebuild, events);
        };
        if next.len() > limit {
            // A single oversized operation still requires a replacement scan.
            return (Changes::Rebuild, events);
        }
        if ids.len() + next.difference(&ids).count() > limit {
            return (Changes::Records(ids), &events[..index]);
        }
        ids.extend(next);
    }
    (Changes::Records(ids), events)
}

fn changes(event: &Pending) -> Changes {
    let mut ids = BTreeSet::new();
    for scope in &event.scopes {
        if let Some(value) = scope.strip_prefix("record:") {
            let mut pieces = value.splitn(3, ':');
            let Ok(kind) = kind(pieces.next().unwrap_or("")) else {
                return Changes::Rebuild;
            };
            let length = pieces.next();
            let Some(id) = pieces.next() else {
                return Changes::Rebuild;
            };
            if length != Some(id.len().to_string().as_str()) || id.is_empty() {
                return Changes::Rebuild;
            }
            // Organization edits can change descendants' derived placement.
            if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
                return Changes::Rebuild;
            }
            ids.insert((kind, id.into()));
        } else if scope.starts_with("native:") {
            return Changes::Rebuild;
        }
    }
    if ids.is_empty() {
        return Changes::Rebuild;
    }
    Changes::Records(ids)
}
pub(super) fn keys(
    record: &openmis_domain::search::Record,
    sort: &openmis_domain::search::SortPlan,
    schema: &Schema,
) -> Result<Vec<Vec<u8>>, SearchError> {
    sort.terms()
        .map(|t| {
            Ok(schema
                .definition(&t.field)?
                .order_key(record.value(&t.field).as_deref())?)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits(operation: &str, ids: &[&str]) -> Pending {
        Pending {
            operation: operation.into(),
            scopes: ids
                .iter()
                .map(|id| format!("record:objects:{}:{id}", id.len()))
                .chain(std::iter::once("records:objects".to_owned()))
                .collect(),
        }
    }

    #[test]
    fn backlog_of_small_edits_does_not_restart_the_full_scan() {
        let events: Vec<_> = (0..256)
            .map(|i| edits(&format!("op-{i}"), &[&format!("id-{i}")]))
            .collect();
        let (plan, selected) = projection_batch(&events, 128);
        assert!(matches!(plan, Changes::Records(ids) if ids.len() == 128));
        assert_eq!(selected.len(), 128);
        assert_eq!(selected.last().unwrap().operation, "op-127");
        let (next, rest) = projection_batch(&events[selected.len()..], 128);
        assert!(matches!(next, Changes::Records(ids) if ids.len() == 128));
        assert_eq!(rest.first().unwrap().operation, "op-128");
        assert_eq!(rest.len(), 128);
    }

    #[test]
    fn projection_batch_never_acknowledges_half_an_operation() {
        let events = [
            edits("first", &["a"]),
            edits("repeat", &["a"]),
            edits("pair", &["b", "c"]),
        ];
        let (plan, selected) = projection_batch(&events, 2);
        assert_eq!(selected.len(), 2);
        assert_eq!(
            plan,
            Changes::Records(BTreeSet::from([(RecordKind::Objects, "a".into())]))
        );
        let (plan, selected) = projection_batch(&events[2..], 1);
        assert_eq!(plan, Changes::Rebuild);
        assert_eq!(selected.len(), 1);
    }

    #[test]
    fn completed_scope_planning_preserves_framed_ids_and_rebuilds_unknown_dependencies() {
        let event = |scopes: &[&str]| Pending {
            operation: "o".into(),
            scopes: scopes.iter().map(|s| (*s).into()).collect(),
        };
        assert_eq!(
            changes(&event(&["record:objects:6:a:測定", "records:objects"])),
            Changes::Rebuild
        );
        assert_eq!(
            changes(&event(&["record:objects:8:a:測定", "records:objects"])),
            Changes::Records(BTreeSet::from([(RecordKind::Objects, "a:測定".into())]))
        );
        for scopes in [
            vec!["native:access"],
            vec!["native:definitions"],
            vec!["record:projects:1:p"],
            vec!["records:objects"],
            vec!["native:future"],
        ] {
            assert_eq!(changes(&event(&scopes)), Changes::Rebuild);
        }
    }
}
