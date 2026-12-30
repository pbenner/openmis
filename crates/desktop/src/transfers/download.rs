use super::{CHUNK_BYTES, OpenSelection, unchanged};
use crate::{Error, credentials::SecretStore, transport::NativeClient};
use openmis_ui::{
    transfers::number,
    transport::{
        HttpBytesRequest,
        transfers::{Download, validate_download_headers},
    },
};
use sha2::Digest;
use std::{collections::BTreeMap, sync::Arc};
mod stream;
use stream::Stream;
pub(super) struct Binding {
    source: Download,
    total: u64,
    digest: Option<String>,
    stream: Arc<tokio::sync::Mutex<Option<Stream>>>,
}
#[derive(serde::Serialize)]
pub struct DownloadReceipt {
    pub offset: String,
    pub digest: String,
    pub finished: bool,
    /// Capacity of the native payload Vec, excluding transport/allocator overhead.
    pub payload_buffer_bytes: String,
}
impl<S: SecretStore + 'static> NativeClient<S> {
    pub async fn download_step(
        &self,
        handle: String,
        source: Download,
        total: String,
        offset: String,
    ) -> Result<DownloadReceipt, Error> {
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        let total = number(&total).map_err(|_| Error::InvalidRange)?;
        let offset = number(&offset).map_err(|_| Error::InvalidRange)?;
        if total > openmis_ui::transfers::MAX_SAFE_BYTES
            || offset > total
            || (offset == total && total != 0)
        {
            return Err(Error::InvalidRange);
        }
        let (digest, stream) = {
            let mut selected = self.selections.lock().map_err(|_| Error::Configuration)?;
            let Some(OpenSelection::Download {
                written,
                binding,
                file,
                modified,
                ..
            }) = selected.files.get_mut(&handle)
            else {
                return Err(Error::Forbidden);
            };
            if *written != offset {
                return Err(Error::InvalidRange);
            }
            unchanged(file, *written, *modified)?;
            let bound = binding.get_or_insert_with(|| {
                Box::new(Binding {
                    source: source.clone(),
                    total,
                    digest: None,
                    stream: Default::default(),
                })
            });
            if bound.source != source || bound.total != total {
                return Err(Error::Forbidden);
            }
            (bound.digest.clone(), bound.stream.clone())
        };
        let mut held = stream.try_lock_owned().map_err(|_| Error::Capacity)?;
        let mut stream = match held.take() {
            Some(stream) => stream,
            None => {
                self.open_download(&source, total, offset, digest.as_deref())
                    .await?
            }
        };
        self.file_session(stream.response.generation, || Ok(()))?;
        let length = (total - offset).min(CHUNK_BYTES);
        let finished = offset + length == total;
        let bytes = stream.read(length, finished).await?;
        let selected = self.selections.clone();
        let generation = stream.response.generation;
        // Keep the per-handle guard through the blocking write. An aborted async
        // caller cannot admit a second step while that write is still running.
        self.file_work(generation, move || {
            let mut selected = selected.lock().map_err(|_| Error::Configuration)?;
            selected.write_range(&handle, offset, &bytes)?;
            let Some(OpenSelection::Download {
                binding: Some(binding),
                written,
                ..
            }) = selected.files.get_mut(&handle)
            else {
                return Err(Error::Forbidden);
            };
            binding.digest = Some(stream.digest.clone());
            let receipt = DownloadReceipt {
                offset: written.to_string(),
                digest: stream.digest.clone(),
                finished,
                payload_buffer_bytes: bytes.capacity().to_string(),
            };
            if !finished {
                *held = Some(stream);
            }
            Ok(receipt)
        })
        .await
    }
    async fn open_download(
        &self,
        source: &Download,
        total: u64,
        offset: u64,
        digest: Option<&str>,
    ) -> Result<Stream, Error> {
        let mut headers = BTreeMap::from([("accept".into(), "application/octet-stream".into())]);
        if total > 0 {
            headers.insert("range".into(), format!("bytes={offset}-{}", total - 1));
        }
        if let Some(hash) = digest {
            headers.insert("if-range".into(), format!("\"sha256:{hash}\""));
        }
        let response = self
            .open_file(HttpBytesRequest {
                method: "GET",
                url: self.resource(&source.segments(), &source.query())?,
                headers,
                body: None,
                success_status: if total == 0 { 200 } else { 206 },
            })
            .await?;
        let digest = validate_download_headers(
            response.status,
            &response.headers,
            total,
            offset,
            total - offset,
            digest,
        )
        .map_err(|_| Error::InvalidResponse)?;
        Ok(Stream::new(response, digest))
    }
    pub fn pause_download(&self, handle: &str) -> Result<(), Error> {
        let selected = self.selections.lock().map_err(|_| Error::Configuration)?;
        let Some(OpenSelection::Download {
            binding: Some(binding),
            ..
        }) = selected.files.get(handle)
        else {
            return Err(Error::Forbidden);
        };
        binding
            .stream
            .try_lock()
            .map_err(|_| Error::Capacity)?
            .take();
        Ok(())
    }
    pub async fn finish_download(&self, handle: String) -> Result<(), Error> {
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        let selected = self.selections.clone();
        tokio::task::spawn_blocking(move || {
            let mut selected = selected.lock().map_err(|_| Error::Configuration)?;
            let Some(OpenSelection::Download {
                binding: Some(binding),
                written,
                hash,
                file,
                modified,
                ..
            }) = selected.files.get(&handle)
            else {
                return Err(Error::Forbidden);
            };
            unchanged(file, *written, *modified)?;
            if *written != binding.total
                || binding.digest.as_deref() != Some(&format!("{:x}", hash.clone().finalize()))
            {
                return Err(Error::InvalidResponse);
            }
            selected.finish_download(&handle)
        })
        .await
        .map_err(|_| Error::Configuration)?
    }
}
