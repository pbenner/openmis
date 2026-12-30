use super::*;
use openmis_coordination::storage_participant::{AssembledContent, StagedFile};
use openmis_domain::transfer::File;
use tokio::sync::mpsc;
pub struct VerifiedUpload {
    pub transfer: Transfer,
    pub files: BTreeMap<String, AssembledContent>,
}
impl<A: TransferAccess> ChunkServices<A> {
    pub async fn verify(
        &self,
        actor: &str,
        id: &str,
        revision: &str,
        checksums: &BTreeMap<String, String>,
    ) -> Result<VerifiedUpload, Error> {
        let _slot = self
            .verifications
            .try_acquire()
            .map_err(|_| Error::Capacity)?;
        tokio::time::timeout(
            self.settings.verification_deadline,
            self.verify_inner(actor, id, revision, checksums),
        )
        .await
        .map_err(|_| Error::Unavailable)?
    }
    async fn verify_inner(
        &self,
        actor: &str,
        id: &str,
        revision: &str,
        checksums: &BTreeMap<String, String>,
    ) -> Result<VerifiedUpload, Error> {
        let t = self
            .transfers
            .get_for_staging(actor, id, (self.clock)())
            .await?;
        writable(&t, revision, (self.clock)())?;
        if checksums.len() != t.manifest.files().len()
            || t.manifest
                .files()
                .iter()
                .any(|f| !checksums.contains_key(&f.file_key))
            || t.received_chunks != t.manifest.chunk_count()
        {
            return Err(Error::Precondition);
        }
        for digest in checksums.values() {
            checksum(digest)?;
        }
        if self
            .transfers
            .control
            .transfer_checksums(actor, id)
            .await?
            .as_ref()
            .is_some_and(|previous| previous != checksums)
        {
            return Err(Error::Conflict);
        }
        let participant = self.storage.get(&t.resource).ok_or(Error::Unavailable)?;
        if t.manifest
            .files()
            .iter()
            .any(|f| f.size_bytes > participant.max_file_bytes())
        {
            return Err(Error::Capacity);
        }
        let mut files = BTreeMap::new();
        for file in t.manifest.files() {
            let (sender, receiver) = mpsc::channel(2);
            let staging = async {
                participant
                    .assemble_parts(
                        stream::Parts::new(receiver),
                        file.size_bytes,
                        &checksums[&file.file_key],
                    )
                    .await
                    .map_err(storage_error)
            };
            let parts = self.parts(actor, id, file, sender);
            let (content, ()) = tokio::try_join!(staging, parts)?;
            files.insert(file.file_key.clone(), content);
        }
        let fresh = self
            .transfers
            .get_for_staging(actor, id, (self.clock)())
            .await?;
        writable(&fresh, revision, (self.clock)())?;
        let transfer = self
            .transfers
            .control
            .seal_transfer(
                actor,
                id,
                revision,
                checksums,
                (self.clock)(),
                self.transfers.settings.epoch,
            )
            .await?;
        Ok(VerifiedUpload { transfer, files })
    }
    async fn parts(
        &self,
        actor: &str,
        id: &str,
        file: &File,
        sender: mpsc::Sender<stream::Message<StagedFile>>,
    ) -> Result<(), Error> {
        let end = file
            .first_chunk_index
            .checked_add(file.chunk_count)
            .ok_or(Error::Invalid)?;
        let mut next = file.first_chunk_index;
        while next < end {
            let page = self
                .transfers
                .control
                .transfer_chunks(actor, id, next.checked_sub(1), 256)
                .await?;
            if page.chunks.is_empty() {
                return Err(Error::Precondition);
            }
            for chunk in page.chunks {
                if next == end {
                    break;
                }
                if chunk.chunk.index != next || chunk.chunk.file_key != file.file_key {
                    return Err(Error::Precondition);
                }
                sender
                    .send(stream::Message::Item(stream::reference(&chunk)))
                    .await
                    .map_err(|_| Error::Unavailable)?;
                next += 1;
            }
        }
        sender
            .send(stream::Message::End)
            .await
            .map_err(|_| Error::Unavailable)
    }
}
