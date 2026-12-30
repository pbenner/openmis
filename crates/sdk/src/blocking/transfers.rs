//! Blocking streams use the same chunk-map, checksum and publication implementation.
use super::Client;
use crate::{MutationOptions, Result, dto, transfers::TransferOptions};
pub struct UploadFile {
    pub file_key: String,
    pub logical_path: String,
    pub size: u64,
    pub reader: Box<dyn std::io::Read + Send>,
}
fn streams(files: Vec<UploadFile>) -> Vec<crate::transfers::UploadFile> {
    files
        .into_iter()
        .map(|file| crate::transfers::UploadFile {
            file_key: file.file_key,
            logical_path: file.logical_path,
            size: file.size,
            reader: Box::pin(super::BlockingReader(file.reader)),
        })
        .collect()
}
impl Client {
    pub fn upload_files(
        &self,
        target: dto::TransferTarget,
        files: Vec<UploadFile>,
        create: &MutationOptions,
        finalize: &MutationOptions,
        options: &TransferOptions,
    ) -> Result<dto::Transfer> {
        self.run(
            self.inner
                .upload_files(target, streams(files), create, finalize, options),
        )
    }
    pub fn resume_upload(
        &self,
        transfer_id: &str,
        files: Vec<UploadFile>,
        finalize: &MutationOptions,
        options: &TransferOptions,
    ) -> Result<dto::Transfer> {
        self.run(
            self.inner
                .resume_upload(transfer_id, streams(files), finalize, options),
        )
    }
}
