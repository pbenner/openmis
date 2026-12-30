//! Public mutable-file views. Native authorization and publication verification
//! remain in the read adapter; private filesystem bindings never become DTO fields.
mod downloads;
pub(crate) mod representation;
use super::{
    files::{AfsBrowse, AfsReadServices, BrowseCursor},
    records::{Page, PageRequest, page_info},
};
pub use downloads::FileDownload;
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_contracts::{Wire, dto};
use openmis_coordination::control::ControlStore;
use openmis_domain::files::Owner;
use serde_json::json;
use std::sync::Arc;

pub struct FileBrowse {
    pub parent_id: Option<String>,
    pub trashed: bool,
    pub page: PageRequest,
}
pub struct EntityFileServices {
    control: ControlStore,
    reads: Arc<AfsReadServices>,
    budget: tokio::sync::Semaphore,
    streams: Arc<tokio::sync::Semaphore>,
}
impl EntityFileServices {
    pub async fn get(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<Page<dto::EntityFile>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        let selected = self.reads.describe(actor, now, id).await?;
        let value = representation::entry(
            &selected.view,
            &selected.entry,
            selected.parent.as_ref().map(|p| p.id.as_str()),
        )?;
        Ok(Page {
            revision: selected.entry.revision,
            value,
        })
    }
    pub fn new(
        control: ControlStore,
        reads: Arc<AfsReadServices>,
        max_concurrent: usize,
    ) -> Result<Self, StorageError> {
        if !(1..=128).contains(&max_concurrent) {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            control,
            reads,
            budget: tokio::sync::Semaphore::new(max_concurrent),
            streams: Arc::new(tokio::sync::Semaphore::new(max_concurrent)),
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        browse: FileBrowse,
    ) -> Result<Page<dto::EntityFilePage>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        let owner_ref = representation::owner(owner)?;
        let identity = json!({"route":"entity_files","owner":owner_ref,"parent_id":browse.parent_id,"trashed":browse.trashed,"limit":browse.page.limit});
        let after: Option<BrowseCursor> = match browse.page.cursor {
            None => None,
            Some(cursor) => Some(
                serde_json::from_value(
                    self.control
                        .resolve_read_cursor(actor, &identity, &cursor)
                        .await
                        .map_err(cursor_error)?,
                )
                .map_err(|_| StorageError::Unavailable)?,
            ),
        };
        let (view, page) = self
            .reads
            .browse(
                actor,
                now,
                owner,
                AfsBrowse {
                    parent_id: browse.parent_id,
                    trashed: browse.trashed,
                    after,
                    limit: browse.page.limit,
                },
            )
            .await?;
        let items = page
            .entries
            .iter()
            .map(|entry| representation::entry(&view, entry, page.parent_id.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        let next = match page.next {
            None => None,
            Some(cursor) => Some(
                self.control
                    .save_read_cursor(
                        actor,
                        &identity,
                        &serde_json::to_value(cursor).map_err(|_| StorageError::Unavailable)?,
                    )
                    .await
                    .map_err(cursor_error)?,
            ),
        };
        let value = dto::EntityFilePage {
            items,
            page: page_info(next),
        };
        value.to_json().map_err(|_| StorageError::Unavailable)?;
        Ok(Page {
            value,
            revision: view.revision,
        })
    }
}
fn cursor_error(e: openmis_coordination::operation::OperationError) -> StorageError {
    super::records::cursor_error(e).into()
}
