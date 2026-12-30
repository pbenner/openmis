//! Bounded private upload streaming. Canonical permissions and control ownership
//! surround byte verification; no native publication transaction is opened here.
mod stream;
mod verification;
use super::transfers::{TransferAccess, TransferServices};
use openmis_coordination::{
    storage_participant::{StorageError, StorageParticipant},
    transfers::{AcceptedChunk, ChunkReceipt, Error, Transfer},
};
use openmis_domain::transfer::State;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::io::AsyncRead;
pub use verification::VerifiedUpload;

#[derive(Debug, Clone)]
pub struct ChunkRequest {
    pub manifest_revision: String,
    pub index: u64,
    pub file_key: String,
    pub file_offset_bytes: u64,
    pub size_bytes: u64,
    pub total_file_bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Copy)]
pub struct ChunkSettings {
    pub max_concurrent: usize,
    pub max_verifications: usize,
    pub chunk_deadline: Duration,
    pub verification_deadline: Duration,
}
pub struct ChunkServices<A> {
    transfers: Arc<TransferServices<A>>,
    storage: BTreeMap<String, StorageParticipant>,
    settings: ChunkSettings,
    chunks: tokio::sync::Semaphore,
    verifications: tokio::sync::Semaphore,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}
fn checksum(value: &str) -> Result<(), Error> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}
fn writable(t: &Transfer, revision: &str, now: i64) -> Result<(), Error> {
    if t.manifest_revision != revision {
        return Err(Error::Precondition);
    }
    if now < t.created_at {
        return Err(Error::Invalid);
    }
    if now >= t.expires_at {
        return Err(Error::Expired);
    }
    if !matches!(t.state, State::Created | State::Uploading | State::Staged) {
        return Err(Error::Precondition);
    }
    Ok(())
}
fn storage_error(error: StorageError) -> Error {
    match error {
        StorageError::Conflict | StorageError::Invalid => Error::Invalid,
        StorageError::Capacity | StorageError::Busy => Error::Capacity,
        StorageError::StaleOwner => Error::StaleOwner,
        _ => Error::Unavailable,
    }
}
impl<A: TransferAccess> ChunkServices<A> {
    pub(crate) fn transfers(&self) -> &Arc<TransferServices<A>> {
        &self.transfers
    }
    pub async fn new(
        transfers: Arc<TransferServices<A>>,
        participants: Vec<StorageParticipant>,
        settings: ChunkSettings,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Result<Self, Error> {
        if !(1..=128).contains(&settings.max_concurrent)
            || !(1..=16).contains(&settings.max_verifications)
            || settings.chunk_deadline.is_zero()
            || settings.chunk_deadline > Duration::from_secs(3600)
            || settings.verification_deadline.is_zero()
            || settings.verification_deadline > Duration::from_secs(86400)
            || participants.is_empty()
            || participants.len() > 256
        {
            return Err(Error::Invalid);
        }
        let installation = transfers
            .control
            .installation()
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Unavailable)?;
        if installation.epoch != transfers.settings.epoch {
            return Err(Error::StaleOwner);
        }
        let mut storage = BTreeMap::new();
        for p in participants {
            if p.installation() != installation.id
                || p.epoch() != transfers.settings.epoch
                || storage.insert(p.resource().to_owned(), p).is_some()
            {
                return Err(Error::Invalid);
            }
        }
        Ok(Self {
            transfers,
            storage,
            settings,
            chunks: tokio::sync::Semaphore::new(settings.max_concurrent),
            verifications: tokio::sync::Semaphore::new(settings.max_verifications),
            clock,
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        id: &str,
        after: Option<u64>,
        limit: usize,
    ) -> Result<openmis_coordination::transfers::ChunkPage, Error> {
        let _slot = self.chunks.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.chunk_deadline, async {
            self.transfers.get(actor, id, (self.clock)()).await?;
            let page = self
                .transfers
                .control
                .transfer_chunks(actor, id, after, limit)
                .await?;
            self.transfers.get(actor, id, (self.clock)()).await?;
            Ok(page)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    pub async fn put<R: AsyncRead + Unpin + Send>(
        &self,
        actor: &str,
        id: &str,
        request: &ChunkRequest,
        reader: R,
    ) -> Result<AcceptedChunk, Error> {
        let _slot = self.chunks.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(
            self.settings.chunk_deadline,
            self.put_inner(actor, id, request, reader),
        )
        .await
        .map_err(|_| Error::Unavailable)?
    }
    async fn put_inner<R: AsyncRead + Unpin + Send>(
        &self,
        actor: &str,
        id: &str,
        request: &ChunkRequest,
        reader: R,
    ) -> Result<AcceptedChunk, Error> {
        let t = self
            .transfers
            .get_for_staging(actor, id, (self.clock)())
            .await?;
        writable(&t, &request.manifest_revision, (self.clock)())?;
        checksum(&request.sha256)?;
        let expected = t
            .manifest
            .chunk(request.index)
            .map_err(|_| Error::Invalid)?;
        let file = t
            .manifest
            .files()
            .iter()
            .find(|f| f.file_key == expected.file_key)
            .ok_or(Error::Unavailable)?;
        if expected.file_key != request.file_key
            || expected.file_offset_bytes != request.file_offset_bytes
            || expected.size_bytes != request.size_bytes
            || file.size_bytes != request.total_file_bytes
        {
            return Err(Error::Invalid);
        }
        let participant = self.storage.get(&t.resource).ok_or(Error::Unavailable)?;
        if file.size_bytes > participant.max_file_bytes() {
            return Err(Error::Capacity);
        }
        let page = self
            .transfers
            .control
            .transfer_chunks(actor, id, request.index.checked_sub(1), 1)
            .await?;
        let prior = page
            .chunks
            .into_iter()
            .find(|c| c.chunk.index == request.index);
        let payload = super::payload::Meter::new();
        if let Some(prior) = prior {
            if prior.sha256 != request.sha256 {
                return Err(Error::Conflict);
            }
            stream::receive(reader, request.size_bytes, &request.sha256, None, payload).await?;
            participant
                .verify_staged(&stream::reference(&prior))
                .await
                .map_err(|_| Error::Unavailable)?;
            self.transfers
                .get_for_staging(actor, id, (self.clock)())
                .await
                .and_then(|t| writable(&t, &request.manifest_revision, (self.clock)()))?;
            return Ok(prior);
        }
        let (sender, receiver) = tokio::sync::mpsc::channel(2);
        let staging = async {
            participant
                .stage_verified(
                    stream::Bytes::new(receiver, payload.clone()),
                    request.size_bytes,
                    &request.sha256,
                )
                .await
                .map_err(storage_error)
        };
        let input = stream::receive(
            reader,
            request.size_bytes,
            &request.sha256,
            Some(sender),
            payload.clone(),
        );
        let (content, ()) = tokio::try_join!(staging, input)?;
        let fresh = self
            .transfers
            .get_for_staging(actor, id, (self.clock)())
            .await?;
        writable(&fresh, &request.manifest_revision, (self.clock)())?;
        let reference = content.reference().map_err(storage_error)?;
        // If a concurrent request already accepted these bytes, its original
        // receipt wins. Unclaimed artifacts remain private for fenced cleanup.
        self.transfers
            .control
            .record_transfer_chunk(ChunkReceipt {
                actor,
                id,
                revision: &request.manifest_revision,
                index: request.index,
                sha256: &reference.sha256,
                staging_token: &reference.token,
                now: (self.clock)(),
                epoch: self.transfers.settings.epoch,
            })
            .await
    }
}
