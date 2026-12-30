use super::*;
use crate::services::files::OpenedFile;

pub struct FileDownload {
    pub file: OpenedFile,
    _stream: tokio::sync::OwnedSemaphorePermit,
}
impl EntityFileServices {
    pub async fn download(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        version: Option<&str>,
    ) -> Result<FileDownload, StorageError> {
        let stream = self
            .streams
            .clone()
            .try_acquire_owned()
            .map_err(|_| StorageError::Capacity)?;
        let file = self.reads.download_version(actor, now, id, version).await?;
        Ok(FileDownload {
            file,
            _stream: stream,
        })
    }
    pub async fn authorize_stream(
        &self,
        actor: &str,
        now: i64,
        download: &FileDownload,
    ) -> Result<(), StorageError> {
        self.reads
            .authorize_stream(actor, now, &download.file)
            .await
    }
}
