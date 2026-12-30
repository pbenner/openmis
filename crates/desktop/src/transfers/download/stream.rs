//! One authenticated HTTP response survives bounded progress steps. Pausing drops
//! the response and its request permit; resume opens a version-pinned range.
use crate::{Error, transport::files::FileResponse};
use bytes::Bytes;
use std::time::Duration;

pub(super) struct Stream {
    pub response: FileResponse,
    pub digest: String,
    pending: Bytes,
}
impl Stream {
    pub fn new(response: FileResponse, digest: String) -> Self {
        Self {
            response,
            digest,
            pending: Bytes::new(),
        }
    }
    pub async fn read(&mut self, length: u64, final_step: bool) -> Result<Vec<u8>, Error> {
        tokio::time::timeout(
            Duration::from_secs(60),
            self.read_bounded(length, final_step),
        )
        .await
        .map_err(|_| Error::Network)?
    }
    async fn read_bounded(&mut self, length: u64, final_step: bool) -> Result<Vec<u8>, Error> {
        if length > super::CHUNK_BYTES {
            return Err(Error::Capacity);
        }
        let length = usize::try_from(length).map_err(|_| Error::Capacity)?;
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            if self.pending.is_empty() {
                self.pending = self
                    .response
                    .reply
                    .chunk()
                    .await
                    .map_err(|_| Error::Network)?
                    .ok_or(Error::InvalidResponse)?;
                if self.pending.len() as u64 > super::CHUNK_BYTES {
                    return Err(Error::Capacity);
                }
            }
            let take = self.pending.len().min(length - bytes.len());
            bytes.extend_from_slice(&self.pending.split_to(take));
        }
        if final_step
            && (!self.pending.is_empty()
                || self
                    .response
                    .reply
                    .chunk()
                    .await
                    .map_err(|_| Error::Network)?
                    .is_some())
        {
            return Err(Error::InvalidResponse);
        }
        Ok(bytes)
    }
}
