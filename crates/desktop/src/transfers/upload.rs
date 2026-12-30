use super::{Selections, jobs::Job};
use crate::{Error, bridge::BridgeRequest, credentials::SecretStore, transport::NativeClient};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_ui::{
    transfers::staging::{self, Failure, Io, LocalFile, Progress, Task},
    transport::{HttpBytesRequest, UiError},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub(super) fn ui_error(error: Error) -> UiError {
    match error {
        Error::SessionExpired => UiError::SessionExpired,
        Error::Network => UiError::Network,
        Error::Incompatible => UiError::Incompatible,
        Error::CredentialStore => UiError::CredentialStore,
        Error::Cancelled => UiError::Cancelled,
        other => UiError::LocalFile(other.to_string()),
    }
}
fn check(status: u16, body: &str) -> Result<(), Failure> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    let problem = dto::Problem::from_json(body).map_err(|_| UiError::Protocol)?;
    if problem.status.as_u64() != Some(u64::from(status)) {
        return Err(UiError::Protocol.into());
    }
    Err(UiError::Problem(Box::new(problem)).into())
}
struct NativeIo<'a, S: SecretStore> {
    client: &'a NativeClient<S>,
    selections: Arc<Mutex<Selections>>,
    job: Arc<Job>,
}
impl<S: SecretStore + 'static> Io for NativeIo<'_, S> {
    fn list_chunks(
        &self,
        id: String,
        cursor: Option<String>,
    ) -> Task<'_, Result<dto::TransferChunkPage, Failure>> {
        Box::pin(async move {
            let mut query = vec![("limit", "25")];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let url = self
                .client
                .resource(&["transfers", &id, "chunks"], &query)
                .map_err(ui_error)?;
            let response = self
                .client
                .request(BridgeRequest {
                    method: "GET".into(),
                    url,
                    headers: BTreeMap::new(),
                    body: None,
                })
                .await
                .map_err(ui_error)?;
            check(response.status, &response.body)?;
            dto::TransferChunkPage::from_json(&response.body).map_err(|_| UiError::Protocol.into())
        })
    }
    fn read_range(
        &self,
        file: String,
        offset: u64,
        length: u64,
    ) -> Task<'_, Result<Vec<u8>, Failure>> {
        let selections = self.selections.clone();
        let job = self.job.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let bytes = selections
                    .lock()
                    .map_err(|_| Error::Configuration)?
                    .read_range(&file, offset, length)?;
                job.observe_payload_buffer(bytes.capacity());
                Ok(bytes)
            })
            .await
            .map_err(|_| UiError::Configuration)?
            .map_err(|e| ui_error(e).into())
        })
    }
    fn put_chunk(
        &self,
        id: String,
        index: u64,
        sha256: String,
        bytes: Vec<u8>,
    ) -> Task<'_, Result<(), Failure>> {
        Box::pin(async move {
            let response = self
                .client
                .bytes(HttpBytesRequest {
                    method: "PUT",
                    url: self
                        .client
                        .resource(&["transfers", &id, "chunks", &index.to_string()], &[])
                        .map_err(ui_error)?,
                    headers: BTreeMap::from([
                        ("content-type".into(), "application/octet-stream".into()),
                        ("x-chunk-sha256".into(), sha256),
                    ]),
                    body: Some(bytes),
                    success_status: 204,
                })
                .await
                .map_err(ui_error)?;
            if response.status != 204 {
                check(
                    response.status,
                    std::str::from_utf8(&response.body).map_err(|_| UiError::Protocol)?,
                )?;
                return Err(UiError::Protocol.into());
            }
            if !response.body.is_empty() {
                return Err(UiError::Protocol.into());
            }
            Ok(())
        })
    }
    fn active(&self) -> bool {
        self.client.is_active() && self.job.active()
    }
    fn progress(&self, progress: Progress) {
        self.job.progress(progress);
    }
}
impl<S: SecretStore + 'static> NativeClient<S> {
    pub fn begin_upload(
        self: &Arc<Self>,
        id: String,
        handles: Vec<String>,
    ) -> Result<String, Error> {
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        self.resource(&["transfers", &id], &[])?;
        let files = self
            .selections
            .lock()
            .map_err(|_| Error::Configuration)?
            .upload_files(&handles)?;
        let (job_id, job) = self.jobs.begin()?;
        let client = self.clone();
        tokio::spawn(async move {
            let result = client.upload(id, files, job.clone()).await;
            job.finish(result);
        });
        Ok(job_id)
    }
    async fn upload(
        &self,
        id: String,
        files: Vec<LocalFile>,
        job: Arc<Job>,
    ) -> Result<dto::FinalizeTransferRequest, Failure> {
        let response = self
            .request(BridgeRequest {
                method: "GET".into(),
                url: self.resource(&["transfers", &id], &[]).map_err(ui_error)?,
                headers: BTreeMap::new(),
                body: None,
            })
            .await
            .map_err(ui_error)?;
        check(response.status, &response.body)?;
        let transfer = dto::Transfer::from_json(&response.body).map_err(|_| UiError::Protocol)?;
        let etag = StrongEtag::parse(response.headers.get("etag").ok_or(UiError::Protocol)?)
            .map_err(|_| UiError::Protocol)?;
        if response.status != 200 || transfer.id.0 != id || etag.revision() != transfer.revision.0 {
            return Err(UiError::Protocol.into());
        }
        if !matches!(
            transfer.state,
            dto::TransferState::Created
                | dto::TransferState::Uploading
                | dto::TransferState::Staged
        ) {
            return Err(Failure::Input(
                "This transfer no longer accepts chunks. Check its current outcome.",
            ));
        }
        staging::upload(
            &NativeIo {
                client: self,
                selections: self.selections.clone(),
                job,
            },
            &transfer,
            &files,
        )
        .await
    }
}
