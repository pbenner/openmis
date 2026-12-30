//! Metadata export bytes remain native and use an already approved destination.
use super::{CHUNK_BYTES, OpenSelection};
use crate::{Error, bridge::BridgeRequest, credentials::SecretStore, transport::NativeClient};
use openmis_ui::artifacts::MetadataSource;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

impl<S: SecretStore + 'static> NativeClient<S> {
    pub async fn export_metadata(
        &self,
        handle: String,
        source: MetadataSource,
        expected_sha256: String,
    ) -> Result<(), Error> {
        let result = self
            .export_metadata_inner(&handle, source, expected_sha256)
            .await;
        if result.is_err() {
            // Only our unchanged partial is removed. An external replacement is
            // preserved by the same descriptor checks as ordinary downloads.
            let _ = self.discard_selection(&handle);
        }
        result
    }
    async fn export_metadata_inner(
        &self,
        handle: &str,
        source: MetadataSource,
        expected_sha256: String,
    ) -> Result<(), Error> {
        if expected_sha256.len() != 64 || !expected_sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::InvalidResponse);
        }
        {
            let selections = self.selections.lock().map_err(|_| Error::Configuration)?;
            if !matches!(
                selections.files.get(handle),
                Some(OpenSelection::Download {
                    written: 0,
                    binding: None,
                    ..
                })
            ) {
                return Err(Error::Forbidden);
            }
        }
        let response = self
            .request(BridgeRequest {
                method: "GET".into(),
                url: self.resource(&source.segments(), &[])?,
                headers: BTreeMap::from([("accept".into(), "application/json".into())]),
                body: None,
            })
            .await?;
        if response.status != 200 {
            return Err(Error::InvalidResponse);
        }
        let content = source
            .canonical(&response.body)
            .map_err(|_| Error::InvalidResponse)?;
        if format!("{:x}", Sha256::digest(content.as_bytes())) != expected_sha256
            || !self.is_active()
        {
            return Err(Error::InvalidResponse);
        }
        let selections = self.selections.clone();
        let handle = handle.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut selected = selections.lock().map_err(|_| Error::Configuration)?;
            for (index, chunk) in content.as_bytes().chunks(CHUNK_BYTES as usize).enumerate() {
                selected.write_range(&handle, index as u64 * CHUNK_BYTES, chunk)?;
            }
            selected.finish_download(&handle)
        })
        .await
        .map_err(|_| Error::Configuration)?
    }
}
