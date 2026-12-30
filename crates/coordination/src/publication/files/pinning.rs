//! Hash only the selected object, on the descriptor retained by the stream.
use super::*;
use sha2::{Digest, Sha256};

impl CommittedFiles {
    pub(in crate::publication) async fn pin_checked(
        &self,
        selection: FileSelection,
        object_key: Option<&str>,
    ) -> Result<PinnedDownload, PublicationError> {
        if selection.version.kind != Kind::File {
            return Err(PublicationError::Invalid);
        }
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let root = self.root.clone();
        let max = self.max_file_bytes;
        let object_key = object_key.map(str::to_owned);
        let inner = tokio::task::spawn_blocking(move || {
            let file = root.file(&selection.path, OFlags::RDONLY, Mode::empty())?;
            let identity = root.pinned_identity(&file, &selection.version, max)?;
            if object_key
                .as_ref()
                .is_some_and(|key| *key != identity.key())
            {
                return Err(StorageError::Conflict);
            }
            let mut digest = Sha256::new();
            let mut offset = 0;
            let mut buffer = [0; 65_536];
            while offset < selection.version.size {
                let count = (selection.version.size - offset).min(buffer.len() as u64) as usize;
                let read = file
                    .read_at(&mut buffer[..count], offset)
                    .map_err(|_| StorageError::Unavailable)?;
                if read == 0 {
                    return Err(StorageError::Conflict);
                }
                digest.update(&buffer[..read]);
                offset += read as u64;
            }
            let mut version = pinned_version(&file, max)?;
            if !version.same_metadata(&selection.version) {
                return Err(StorageError::Conflict);
            }
            let digest = format!("{:x}", digest.finalize());
            if selection
                .version
                .digest
                .as_ref()
                .is_some_and(|expected| expected != &digest)
            {
                return Err(StorageError::Conflict);
            }
            version.digest = Some(digest);
            Ok(PinnedFile {
                file,
                version,
                max_file_bytes: max,
                _budget: budget,
                reading: Arc::new(tokio::sync::Semaphore::new(1)),
            })
        })
        .await
        .map_err(|_| PublicationError::Unavailable)??;
        Ok(PinnedDownload {
            inner: Arc::new(inner),
            until: Instant::now() + self.max_lifetime,
            chunk_deadline: self.chunk_deadline,
        })
    }
}
