//! Public transfer controls and bounded byte requests share the configured client.
use super::*;
use crate::transfers::{CHUNK_BYTES, Manifest, digest_valid};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Download {
    Dataset { dataset: String, file: String },
    EntityFile { file: String, version: String },
}
impl Download {
    pub fn segments(&self) -> Vec<&str> {
        match self {
            Self::Dataset { dataset, file } => vec!["datasets", dataset, "files", file, "content"],
            Self::EntityFile { file, .. } => vec!["entity-files", file, "content"],
        }
    }
    pub fn query(&self) -> Vec<(&str, &str)> {
        match self {
            Self::EntityFile { version, .. } => vec![("version", version)],
            _ => vec![],
        }
    }
}
pub struct DownloadChunk {
    pub bytes: Vec<u8>,
    pub sha256: String,
}
impl Client {
    pub async fn get_transfer(&self, id: &str) -> Result<dto::Transfer, UiError> {
        let response = self
            .request("GET", &["transfers", id], &[], None, BTreeMap::new())
            .await?;
        let transfer = dto::Transfer::from_json(&response.body).map_err(|_| UiError::Protocol)?;
        let etag = StrongEtag::parse(response.headers.get("etag").ok_or(UiError::Protocol)?)
            .map_err(|_| UiError::Protocol)?;
        if response.status != 200 || transfer.id.0 != id || etag.revision() != transfer.revision.0 {
            return Err(UiError::Protocol);
        }
        Manifest::from_transfer(&transfer).map_err(|_| UiError::Protocol)?;
        Ok(transfer)
    }
    pub async fn list_transfer_chunks(
        &self,
        id: &str,
        cursor: Option<&str>,
    ) -> Result<dto::TransferChunkPage, UiError> {
        self.get(&["transfers", id, "chunks"], &files::paging(cursor))
            .await
    }
    pub async fn create_transfer(
        &self,
        key: &str,
        input: &dto::CreateTransferRequest,
    ) -> Result<dto::Operation, UiError> {
        let body = input.to_json().map_err(|_| UiError::Protocol)?;
        if body.len() > CHUNK_BYTES as usize {
            return Err(UiError::Capacity);
        }
        self.management_body("POST", &["transfers"], key, None, Some(body))
            .await
    }
    pub async fn finalize_transfer(
        &self,
        id: &str,
        key: &str,
        input: &dto::FinalizeTransferRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["transfers", id, "finalize"],
            key,
            Some(&input.manifest_revision.0),
            input,
        )
        .await
    }
    pub async fn cancel_transfer(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["transfers", id], key, Some(revision), None)
            .await
    }
    async fn byte_response(&self, request: HttpBytesRequest) -> Result<HttpBytesResponse, UiError> {
        let status = request.success_status;
        let response = self.transport.send_bytes(request).await?;
        if response.body.len() > CHUNK_BYTES as usize {
            return Err(UiError::Capacity);
        }
        if !(200..300).contains(&response.status) {
            if response.status == 401 {
                self.forget_session();
            }
            let text = std::str::from_utf8(&response.body).map_err(|_| UiError::Protocol)?;
            let problem = dto::Problem::from_json(text).map_err(|_| UiError::Protocol)?;
            if problem.status.as_u64() != Some(u64::from(response.status)) {
                return Err(UiError::Protocol);
            }
            return Err(UiError::Problem(Box::new(problem)));
        }
        if response.status != status {
            return Err(UiError::Protocol);
        }
        Ok(response)
    }
    pub async fn put_transfer_chunk(
        &self,
        id: &str,
        index: u64,
        sha256: &str,
        bytes: Vec<u8>,
    ) -> Result<(), UiError> {
        if bytes.is_empty() || bytes.len() > CHUNK_BYTES as usize || !digest_valid(sha256) {
            return Err(UiError::Protocol);
        }
        let mut headers = BTreeMap::from([
            ("content-type".into(), "application/octet-stream".into()),
            ("x-chunk-sha256".into(), sha256.into()),
            ("accept".into(), "application/json".into()),
        ]);
        if let Some(csrf) = self.csrf.lock().map_err(|_| UiError::Protocol)?.clone() {
            headers.insert("x-csrf-token".into(), csrf);
        }
        // Fetch sets Content-Length from the bounded Uint8Array body.
        let response = self
            .byte_response(HttpBytesRequest {
                method: "PUT",
                url: self
                    .endpoint
                    .resource(&["transfers", id, "chunks", &index.to_string()], &[])?,
                headers,
                body: Some(bytes),
                success_status: 204,
            })
            .await?;
        if !response.body.is_empty() {
            return Err(UiError::Protocol);
        }
        Ok(())
    }
    pub fn download_url(&self, source: &Download) -> Result<String, UiError> {
        self.endpoint.resource(&source.segments(), &source.query())
    }
    pub async fn download_range(
        &self,
        source: &Download,
        total: u64,
        offset: u64,
        digest: Option<&str>,
    ) -> Result<DownloadChunk, UiError> {
        if offset > total
            || (offset == total && total != 0)
            || total > crate::transfers::manifest::MAX_SAFE_BYTES
            || digest.is_some_and(|s| !digest_valid(s))
        {
            return Err(UiError::Protocol);
        }
        let length = (total - offset).min(CHUNK_BYTES);
        let mut headers = BTreeMap::from([("accept".into(), "application/octet-stream".into())]);
        if length != 0 {
            headers.insert(
                "range".into(),
                format!("bytes={}-{}", offset, offset + length - 1),
            );
        }
        if let Some(digest) = digest {
            headers.insert("if-range".into(), format!("\"sha256:{digest}\""));
        }
        let response = self
            .byte_response(HttpBytesRequest {
                method: "GET",
                url: self.download_url(source)?,
                headers,
                body: None,
                success_status: if total == 0 { 200 } else { 206 },
            })
            .await?;
        validate_download_reply(response, total, offset, digest)
    }
}

/// The same strict range and version checks are used by native streaming.
pub fn validate_download_reply(
    response: HttpBytesResponse,
    total: u64,
    offset: u64,
    digest: Option<&str>,
) -> Result<DownloadChunk, UiError> {
    let length = total.saturating_sub(offset).min(CHUNK_BYTES);
    let sha256 = validate_download_headers(
        response.status,
        &response.headers,
        total,
        offset,
        length,
        digest,
    )?;
    if response.body.len() as u64 != length {
        return Err(UiError::Protocol);
    }
    Ok(DownloadChunk {
        bytes: response.body,
        sha256,
    })
}

/// Verify an explicitly requested range before accepting any streamed bytes.
pub fn validate_download_headers(
    status: u16,
    headers: &BTreeMap<String, String>,
    total: u64,
    offset: u64,
    length: u64,
    digest: Option<&str>,
) -> Result<String, UiError> {
    if offset > total
        || (offset == total && total != 0)
        || total > crate::transfers::manifest::MAX_SAFE_BYTES
        || digest.is_some_and(|s| !digest_valid(s))
        || length > total.saturating_sub(offset)
        || (length == 0 && total != 0)
        || status != if total == 0 { 200 } else { 206 }
    {
        return Err(UiError::Protocol);
    }
    let sha256 = headers
        .get("x-content-sha256")
        .filter(|s| digest_valid(s))
        .ok_or(UiError::Protocol)?
        .clone();
    if !headers.get("content-type").is_some_and(|value| {
        openmis_contracts::matches_media_type(value, "application/octet-stream")
    }) || headers.get("accept-ranges").map(String::as_str) != Some("bytes")
        || headers.get("content-length") != Some(&length.to_string())
        || headers.get("etag") != Some(&format!("\"sha256:{sha256}\""))
        || digest.is_some_and(|d| d != sha256)
        || (length != 0
            && headers.get("content-range")
                != Some(&format!(
                    "bytes {}-{}/{}",
                    offset,
                    offset + length - 1,
                    total
                )))
        || (length == 0 && headers.contains_key("content-range"))
    {
        return Err(UiError::Protocol);
    }
    Ok(sha256)
}
