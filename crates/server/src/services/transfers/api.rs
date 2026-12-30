//! Explicit transport assembly over the same admission and chunk services as the worker.
use super::*;
use crate::services::{
    chunks::{ChunkRequest, ChunkServices},
    records::{Page, PageRequest, page_info},
};
use openmis_coordination::{
    inspection::PublicOperation,
    operation::{Admission, OperationRequest},
    transfers::StopError,
};
use serde_json::json;
use std::{pin::Pin, sync::Arc};
pub type UploadReader = Box<dyn tokio::io::AsyncRead + Unpin + Send>;
type ResultFuture<'a, T, E = Error> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;
pub trait TransferApi: Send + Sync {
    fn create(&self, request: OperationRequest, now: i64) -> ResultFuture<'_, Admission>;
    fn get<'a>(&'a self, actor: &'a str, id: &'a str, now: i64) -> ResultFuture<'a, dto::Transfer>;
    fn cancel(&self, request: OperationRequest, now: i64)
    -> ResultFuture<'_, Admission, StopError>;
    fn list<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ResultFuture<'a, Page<dto::TransferChunkPage>>;
    fn chunk<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        index: u64,
        size: u64,
        sha: String,
        now: i64,
    ) -> ResultFuture<'a, ChunkRequest>;
    fn put<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        request: &'a ChunkRequest,
        reader: UploadReader,
    ) -> ResultFuture<'a, ()>;
    fn finalize<'a>(
        &'a self,
        request: &'a OperationRequest,
        now: i64,
    ) -> ResultFuture<'a, Vec<String>>;
    fn visible<'a>(
        &'a self,
        actor: &'a str,
        receipt: &'a PublicOperation,
        now: i64,
    ) -> ResultFuture<'a, bool>;
}
pub struct TransferHttpServices<A> {
    chunks: Arc<ChunkServices<A>>,
}
impl<A: TransferAccess> TransferHttpServices<A> {
    pub fn new(chunks: Arc<ChunkServices<A>>) -> Self {
        Self { chunks }
    }
    async fn list_inner(
        &self,
        actor: &str,
        id: &str,
        page: PageRequest,
        now: i64,
    ) -> Result<Page<dto::TransferChunkPage>, Error> {
        if !(1..=200).contains(&page.limit) {
            return Err(Error::Invalid);
        }
        let services = self.chunks.transfers();
        let before = services.get(actor, id, now).await?;
        let identity = json!({"route":"transfer_chunks","id":id,"limit":page.limit});
        let after = match page.cursor {
            None => None,
            Some(cursor) => {
                let value = services
                    .control
                    .resolve_read_cursor(actor, &identity, &cursor)
                    .await
                    .map_err(cursor_error)?;
                if value["version"] != before.version
                    || value["revision"] != before.manifest_revision
                {
                    return Err(Error::StaleCursor);
                }
                Some(value["index"].as_u64().ok_or(Error::Unavailable)?)
            }
        };
        let result = self
            .chunks
            .list(actor, id, after, page.limit as usize)
            .await?;
        let next = if result.has_more {
            let last = result.chunks.last().ok_or(Error::Unavailable)?;
            Some(services.control.save_read_cursor(actor, &identity, &json!({"version":before.version,"revision":before.manifest_revision,"index":last.chunk.index})).await.map_err(cursor_error)?)
        } else {
            None
        };
        let items = result.chunks.into_iter().map(|c| {
            let at = chrono::DateTime::from_timestamp(c.received_at, 0).ok_or(Error::Unavailable)?.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            dto::TransferChunk::from_json(&json!({"index":c.chunk.index.to_string(),"file_key":c.chunk.file_key,"file_offset_bytes":c.chunk.file_offset_bytes.to_string(),"size_bytes":c.chunk.size_bytes.to_string(),"sha256":c.sha256,"received_at":at}).to_string()).map_err(|_| Error::Unavailable)
        }).collect::<Result<Vec<_>, _>>()?;
        if services.get(actor, id, now).await?.version != before.version {
            return Err(Error::StaleCursor);
        }
        Ok(Page {
            value: dto::TransferChunkPage {
                items,
                page: page_info(next),
            },
            revision: format!("{}:{}", before.manifest_revision, before.version),
        })
    }
}
fn cursor_error(e: openmis_coordination::operation::OperationError) -> Error {
    use openmis_coordination::operation::OperationError;
    match e {
        OperationError::Invalid => Error::Invalid,
        OperationError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
impl<A: TransferAccess> TransferApi for TransferHttpServices<A> {
    fn create(&self, request: OperationRequest, now: i64) -> ResultFuture<'_, Admission> {
        Box::pin(self.chunks.transfers().create_operation(request, now))
    }
    fn get<'a>(&'a self, actor: &'a str, id: &'a str, now: i64) -> ResultFuture<'a, dto::Transfer> {
        Box::pin(self.chunks.transfers().status(actor, id, now))
    }
    fn cancel(
        &self,
        request: OperationRequest,
        now: i64,
    ) -> ResultFuture<'_, Admission, StopError> {
        Box::pin(self.chunks.transfers().cancel(request, now))
    }
    fn list<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ResultFuture<'a, Page<dto::TransferChunkPage>> {
        Box::pin(self.list_inner(actor, id, page, now))
    }
    fn chunk<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        index: u64,
        size: u64,
        sha: String,
        now: i64,
    ) -> ResultFuture<'a, ChunkRequest> {
        Box::pin(async move {
            let t = self
                .chunks
                .transfers()
                .get_for_staging(actor, id, now)
                .await?;
            let chunk = t.manifest.chunk(index).map_err(|_| Error::Invalid)?;
            let file = t
                .manifest
                .files()
                .iter()
                .find(|f| f.file_key == chunk.file_key)
                .ok_or(Error::Unavailable)?;
            if size != chunk.size_bytes {
                return Err(Error::Invalid);
            }
            Ok(ChunkRequest {
                manifest_revision: t.manifest_revision,
                index,
                file_key: chunk.file_key,
                file_offset_bytes: chunk.file_offset_bytes,
                size_bytes: size,
                total_file_bytes: file.size_bytes,
                sha256: sha,
            })
        })
    }
    fn put<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        request: &'a ChunkRequest,
        reader: UploadReader,
    ) -> ResultFuture<'a, ()> {
        Box::pin(async move {
            self.chunks
                .put(actor, id, request, reader)
                .await
                .map(|_| ())
        })
    }
    fn finalize<'a>(
        &'a self,
        request: &'a OperationRequest,
        now: i64,
    ) -> ResultFuture<'a, Vec<String>> {
        Box::pin(async move {
            let id = request
                .identity
                .target
                .strip_prefix("transfer:")
                .ok_or(Error::Invalid)?;
            if request.identity.operation_id != "finalize_transfer" {
                return Err(Error::Invalid);
            }
            let body =
                dto::FinalizeTransferRequest::from_json(&request.identity.payload.to_string())
                    .map_err(|_| Error::Invalid)?;
            let t = self
                .chunks
                .transfers()
                .get_for_staging(&request.principal, id, now)
                .await?;
            if request.identity.preconditions
                != std::collections::BTreeMap::from([(
                    "if-match".into(),
                    format!("\"{}\"", t.manifest_revision),
                )])
                || body.manifest_revision.0 != t.manifest_revision
            {
                return Err(Error::Precondition);
            }
            let checksums: std::collections::BTreeSet<_> = body
                .file_checksums
                .iter()
                .map(|f| f.file_key.as_str())
                .collect();
            if checksums.len() != body.file_checksums.len()
                || checksums.len() != t.manifest.files().len()
                || t.manifest
                    .files()
                    .iter()
                    .any(|f| !checksums.contains(f.file_key.as_str()))
            {
                return Err(Error::Invalid);
            }
            Ok(vec![format!("transfer:{}", t.id)])
        })
    }
    fn visible<'a>(
        &'a self,
        actor: &'a str,
        receipt: &'a PublicOperation,
        now: i64,
    ) -> ResultFuture<'a, bool> {
        Box::pin(async move {
            let (principal, operation, target, targets) = match receipt {
                PublicOperation::Native(r) => {
                    (&r.principal, &r.operation_id, &r.target, &r.targets)
                }
                PublicOperation::Queued(r) => {
                    (&r.principal, &r.job.kind, &r.target, &r.visibility_targets)
                }
            };
            let id = if operation == "create_transfer" {
                if target != "transfers" || targets.len() != 1 {
                    return Ok(false);
                }
                targets[0].strip_prefix("transfer:")
            } else if matches!(operation.as_str(), "cancel_transfer" | "finalize_transfer") {
                target.strip_prefix("transfer:")
            } else {
                return Ok(false);
            };
            let Some(id) = id else {
                return Ok(false);
            };
            let services = self.chunks.transfers();
            let t = match services.control.transfer(principal, id).await {
                Ok(t) => t,
                Err(Error::NotFound) => return Ok(false),
                Err(e) => return Err(e),
            };
            match services.access.check_visibility(actor, &t, now).await {
                Ok(()) => Ok(true),
                Err(Error::NotFound) => Ok(false),
                Err(e) => Err(e),
            }
        })
    }
}
