//! Public native file identifiers, paging and pinned downloads. Storage bindings
//! and filesystem capabilities are injected by trusted deployment assembly.
use super::{
    records::{Page, PageRequest, cursor_error, page_info},
    representation::{storage_metadata, timestamp},
};
use openmis_compatibility::openbis_7_0::storage::{
    FileBrowse, FileCursor, StorageAvailability, StorageError, StorageReader,
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    publication::{NativeCommittedFiles, PinnedDownload, Publication},
};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub struct DatasetFileServices {
    reader: StorageReader<Publication, NativeCommittedFiles>,
    control: ControlStore,
    streams: Arc<Semaphore>,
}
pub struct Download {
    pub pinned: PinnedDownload,
    pub(crate) _stream: OwnedSemaphorePermit,
}
fn control_error(error: openmis_coordination::operation::OperationError) -> StorageError {
    cursor_error(error).into()
}
impl DatasetFileServices {
    pub fn new(
        reader: StorageReader<Publication, NativeCommittedFiles>,
        control: ControlStore,
        max_streams: usize,
    ) -> Result<Self, StorageError> {
        if !(1..=4096).contains(&max_streams) {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            reader,
            control,
            streams: Arc::new(Semaphore::new(max_streams)),
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        dataset: &str,
        page: PageRequest,
    ) -> Result<Page<dto::DatasetFilePage>, StorageError> {
        let identity = json!({"route":"dataset_files","dataset":dataset,"limit":page.limit});
        let after: Option<FileCursor> = match page.cursor {
            Some(cursor) => Some(
                serde_json::from_value(
                    self.control
                        .resolve_read_cursor(actor, &identity, &cursor)
                        .await
                        .map_err(control_error)?,
                )
                .map_err(|_| StorageError::Unavailable)?,
            ),
            None => None,
        };
        let data = self
            .reader
            .list(
                actor,
                now,
                dataset,
                FileBrowse {
                    after,
                    limit: page.limit,
                },
            )
            .await?;
        let paths = data
            .items
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>();
        let ids = self
            .control
            .save_file_references(dataset, &paths)
            .await
            .map_err(control_error)?;
        let availability = match data.availability {
            StorageAvailability::Available => "available",
            StorageAvailability::Unavailable => "unavailable",
            StorageAvailability::Archived => "archived",
            StorageAvailability::External => "external",
            StorageAvailability::Container => "container",
        };
        let items=data.items.iter().zip(ids).map(|(f,id)|{
            let modified=f.modified_unix_micros.map(timestamp).transpose().map_err(|_|StorageError::Unavailable)?;
            Ok(json!({"id":id,"dataset_id":dataset,"logical_path":f.path,"directory":f.directory,"size_bytes":f.size.map(|s|s.to_string()),"availability":if availability=="container"{"unavailable"}else{availability},"native_metadata":json!({"modified_at":modified,"crc32":f.crc32.map(|v|v.to_string()),"opaque_checksum":f.checksum}).to_string()}))
        }).collect::<Result<Vec<_>,StorageError>>()?;
        let next = match data.next {
            Some(cursor) => Some(
                self.control
                    .save_read_cursor(
                        actor,
                        &identity,
                        &serde_json::to_value(cursor).map_err(|_| StorageError::Unavailable)?,
                    )
                    .await
                    .map_err(control_error)?,
            ),
            None => None,
        };
        let storage =
            storage_metadata(&data.native_storage).map_err(|_| StorageError::Unavailable)?;
        let value=dto::DatasetFilePage::from_json(&json!({"items":items,"page":page_info(next),"storage":{"availability":availability,"index_available":data.index_available,"native_metadata":storage.to_string()}}).to_string()).map_err(|_|StorageError::Unavailable)?;
        Ok(Page {
            value,
            revision: data.revision,
        })
    }
    pub async fn download(
        &self,
        actor: &str,
        now: i64,
        dataset: &str,
        file: &str,
    ) -> Result<Download, StorageError> {
        let stream = self
            .streams
            .clone()
            .try_acquire_owned()
            .map_err(|_| StorageError::Capacity)?;
        // Permission/availability precedes derived-reference resolution. Resolving
        // an opaque ID does not authorize either its dataset or its logical path.
        self.reader.check_download(actor, now, dataset).await?;
        let path = self
            .control
            .resolve_file_reference(dataset, file)
            .await
            .map_err(control_error)?
            .ok_or(StorageError::NotFound)?;
        if path.is_empty() {
            return Err(StorageError::NotFound);
        }
        let pinned = self.reader.download(actor, now, dataset, &path).await?;
        Ok(Download {
            pinned,
            _stream: stream,
        })
    }
    pub async fn authorize_stream(
        &self,
        actor: &str,
        now: i64,
        dataset: &str,
    ) -> Result<(), StorageError> {
        self.reader.check_download(actor, now, dataset).await
    }
}
