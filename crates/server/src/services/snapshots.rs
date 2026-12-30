//! Authorized views of OpenMIS-only groups. Immutable metadata remains readable
//! when native bytes are unavailable; byte availability is checked by downloads.
mod paging;
mod representation;
use super::{
    files::AfsReadServices,
    records::{Page, PageRequest, page_info},
};
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_contracts::dto;
use openmis_coordination::{
    control::ControlStore,
    file_extensions::{FileSnapshot, OwnerRef},
};
use openmis_domain::files::Owner;
use serde_json::json;
use std::{sync::Arc, time::Duration};

pub struct SnapshotServices {
    control: ControlStore,
    reads: Arc<AfsReadServices>,
    budget: tokio::sync::Semaphore,
    deadline: Duration,
}
impl SnapshotServices {
    pub fn new(
        control: ControlStore,
        reads: Arc<AfsReadServices>,
        max_concurrent: usize,
        deadline: Duration,
    ) -> Result<Self, StorageError> {
        if !(1..=128).contains(&max_concurrent)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            control,
            reads,
            budget: tokio::sync::Semaphore::new(max_concurrent),
            deadline,
        })
    }
    pub async fn get(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<Page<dto::Snapshot>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            let (snapshot, _) = self.authorized(actor, now, id).await?;
            Ok(Page {
                value: representation::snapshot(&snapshot)?,
                revision: snapshot.revision,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        page: PageRequest,
    ) -> Result<Page<dto::SnapshotPage>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            paging::limit(page.limit)?;
            let owner_ref = representation::owner(owner)?;
            let before = self.reads.owner_view(actor, now, owner).await?;
            let query = json!({"route":"snapshots","owner":owner_ref,"limit":page.limit});
            let cursor = self
                .restore(actor, &query, page.cursor.as_deref(), &before.revision)
                .await?;
            let mut rows = self
                .control
                .file_snapshot_summaries(&owner_ref, cursor.as_deref(), page.limit)
                .await
                .map_err(paging::control_error)?;
            let after = self.reads.owner_view(actor, now, owner).await?;
            if before.revision != after.revision {
                return Err(StorageError::Unavailable);
            }
            let has_more = rows.len() > page.limit as usize;
            rows.truncate(page.limit as usize);
            let next = if has_more {
                rows.last().map(|r| r.id.clone())
            } else {
                None
            };
            let next = self.save(actor, &query, next, &before.revision).await?;
            let items = rows
                .iter()
                .map(representation::summary)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Page {
                value: dto::SnapshotPage {
                    items,
                    page: page_info(next),
                },
                revision: before.revision,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub async fn entries(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        page: PageRequest,
    ) -> Result<Page<dto::SnapshotEntryPage>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            paging::limit(page.limit)?;
            let (snapshot, view_revision) = self.authorized(actor, now, id).await?;
            let query = json!({"route":"snapshot_entries","id":id,"limit":page.limit});
            let cursor = self
                .restore(actor, &query, page.cursor.as_deref(), &view_revision)
                .await?;
            let mut entries: Vec<_> = snapshot
                .manifest
                .entries
                .iter()
                .filter(|e| cursor.as_ref().is_none_or(|last| &e.logical_path > last))
                .collect();
            entries.sort_unstable_by(|a, b| a.logical_path.cmp(&b.logical_path));
            let has_more = entries.len() > page.limit as usize;
            entries.truncate(page.limit as usize);
            let next = if has_more {
                entries.last().map(|e| e.logical_path.clone())
            } else {
                None
            };
            let next = self.save(actor, &query, next, &view_revision).await?;
            let items = entries
                .into_iter()
                .map(representation::entry)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Page {
                value: dto::SnapshotEntryPage {
                    items,
                    page: page_info(next),
                },
                revision: snapshot.revision,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    async fn authorized(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<(FileSnapshot, String), StorageError> {
        let snapshot = self
            .control
            .file_snapshot(id)
            .await
            .map_err(paging::control_error)?
            .ok_or(StorageError::NotFound)?;
        let owner = representation::domain_owner(&snapshot.manifest.owner)?;
        let before = self.reads.owner_view(actor, now, &owner).await?;
        // The first lookup identifies the owner only. A second lookup inside the
        // verified view prevents a concurrent retirement from returning a group.
        let current = self
            .control
            .file_snapshot(id)
            .await
            .map_err(paging::control_error)?
            .ok_or(StorageError::NotFound)?;
        let after = self.reads.owner_view(actor, now, &owner).await?;
        if snapshot != current || before.revision != after.revision {
            return Err(StorageError::Unavailable);
        }
        Ok((current, after.revision))
    }
}
