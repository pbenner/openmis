//! Verified private transfer artifacts. All I/O is anchored to the configured
//! staging descriptor; references come only from principal-scoped control records.
mod parts;
use super::{
    StagedContent, StorageError, StorageParticipant,
    manifest::{Artifact, Kind},
};
use std::io::Read;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    pub token: String,
    pub size_bytes: u64,
    pub sha256: String,
}
/// A newly assembled private file, owned by one finalizer. Unlike a restored
/// staged capability it cannot be cloned and has not been admitted for publication.
#[derive(Debug)]
pub struct AssembledContent(pub(super) StagedContent);
impl AssembledContent {
    pub fn reference(&self) -> Result<StagedFile, StorageError> {
        self.0.reference()
    }
    /// Transfer ownership to a single-file publication (for example mutable AFS).
    pub fn into_staged(self) -> StagedContent {
        self.0
    }
}
impl StagedFile {
    fn validate(&self) -> Result<(), StorageError> {
        let uuid = self.token.len() == 36
            && self.token.bytes().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == b'-'
                } else {
                    c.is_ascii_digit() || (b'a'..=b'f').contains(&c)
                }
            });
        if !uuid {
            return Err(StorageError::Invalid);
        }
        checksum(&self.sha256)
    }
}
impl StagedContent {
    /// A private transfer receipt, never an API storage path or publication proof.
    pub fn reference(&self) -> Result<StagedFile, StorageError> {
        if self.0.version.kind != Kind::File {
            return Err(StorageError::Invalid);
        }
        Ok(StagedFile {
            token: self.0.id.clone(),
            size_bytes: self.0.version.size,
            sha256: self.0.version.digest.clone().ok_or(StorageError::Invalid)?,
        })
    }
}
fn checksum(value: &str) -> Result<(), StorageError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        Err(StorageError::Invalid)
    } else {
        Ok(())
    }
}
fn complete(
    inner: &super::Inner,
    image: StagedContent,
    size: u64,
    digest: &str,
) -> Result<StagedContent, StorageError> {
    if image.0.version.size != size || image.0.version.digest.as_deref() != Some(digest) {
        // Exclusive, newly created and never returned/admitted: only this object
        // is removed. Existing accepted chunks and native content are untouched.
        inner.roots.staging.remove(&image.0.id, &image.0.version)?;
        return Err(StorageError::Conflict);
    }
    Ok(image)
}
impl StorageParticipant {
    /// Assemble fresh finalizer-owned content while retaining every accepted chunk.
    pub async fn assemble_parts<I>(
        &self,
        parts: I,
        size: u64,
        digest: &str,
    ) -> Result<AssembledContent, StorageError>
    where
        I: Iterator<Item = Result<StagedFile, StorageError>> + Send + 'static,
    {
        self.stage_parts(parts, size, digest)
            .await
            .map(AssembledContent)
    }
    pub async fn stage_verified<R: Read + Send + 'static>(
        &self,
        reader: R,
        size: u64,
        digest: &str,
    ) -> Result<StagedContent, StorageError> {
        checksum(digest)?;
        if size > self.inner.settings.max_file_bytes {
            return Err(StorageError::Capacity);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let token = self.inner.store.storage_token().await?;
        let digest = digest.to_owned();
        self.blocking(move |inner| {
            let mut settings = inner.settings.clone();
            settings.max_file_bytes = size;
            let image = inner.roots.stage_file(&token, reader, &settings)?;
            complete(&inner, image, size, &digest)
        })
        .await
    }
    /// Reopens only a durable private reference. Publication admission still pins
    /// this exact artifact version and current generation before it can be used.
    pub async fn restore_staged(
        &self,
        reference: &StagedFile,
    ) -> Result<StagedContent, StorageError> {
        reference.validate()?;
        if reference.size_bytes > self.inner.settings.max_file_bytes {
            return Err(StorageError::Capacity);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let reference = reference.clone();
        self.blocking(move |inner| {
            let version = inner
                .roots
                .staging
                .version(&reference.token, true, reference.size_bytes)?
                .ok_or(StorageError::Unavailable)?;
            if version.kind != Kind::File
                || version.size != reference.size_bytes
                || version.digest.as_deref() != Some(&reference.sha256)
            {
                return Err(StorageError::Conflict);
            }
            Ok(StagedContent(Artifact {
                id: reference.token,
                version,
            }))
        })
        .await
    }
    pub async fn verify_staged(&self, reference: &StagedFile) -> Result<(), StorageError> {
        self.restore_staged(reference).await.map(|_| ())
    }
    /// A bounded metadata iterator can be backed by a producer that reads control
    /// pages. At most one source file is open; no complete payload is buffered.
    pub async fn stage_parts<I>(
        &self,
        parts: I,
        size: u64,
        digest: &str,
    ) -> Result<StagedContent, StorageError>
    where
        I: Iterator<Item = Result<StagedFile, StorageError>> + Send + 'static,
    {
        checksum(digest)?;
        if size > self.inner.settings.max_file_bytes {
            return Err(StorageError::Capacity);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let token = self.inner.store.storage_token().await?;
        let digest = digest.to_owned();
        self.blocking(move |inner| {
            let reader = parts::Reader::new(inner.roots.staging.clone(), parts);
            let mut settings = inner.settings.clone();
            settings.max_file_bytes = size;
            let image = inner.roots.stage_file(&token, reader, &settings)?;
            complete(&inner, image, size, &digest)
        })
        .await
    }
}
