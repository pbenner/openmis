//! Bounded multi-file streaming, exact resume receipts and explicit publication waits.
use crate::{
    Client, ConditionalMutationOptions, Error, MutationOptions, Result, UploadStream, dto,
    helpers::{Pager, PaginationOptions, WaitOptions},
    values::Presence,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use tokio::io::AsyncReadExt;

pub const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
pub struct UploadFile {
    pub file_key: String,
    pub logical_path: String,
    pub size: u64,
    pub reader: UploadStream,
}
#[derive(Clone, Debug)]
pub struct TransferOptions {
    pub max_resume_chunks: usize,
    pub wait: WaitOptions,
}
impl Default for TransferOptions {
    fn default() -> Self {
        Self {
            max_resume_chunks: 100_000,
            wait: WaitOptions {
                timeout: std::time::Duration::from_secs(600),
                ..WaitOptions::default()
            },
        }
    }
}
fn protocol() -> Error {
    Error::Protocol {
        schema: "Transfer",
        path: String::new(),
    }
}
fn number(value: &dto::UnsignedString) -> Result<u64> {
    value.0.parse().map_err(|_| protocol())
}
fn inputs(files: &[UploadFile]) -> Result<Vec<dto::TransferFileInput>> {
    if !(1..=10000).contains(&files.len()) {
        return Err(Error::Configuration(
            "supply 1..10000 files; empty files are supported",
        ));
    }
    let (mut keys, mut paths) = (BTreeSet::new(), BTreeSet::new());
    files
        .iter()
        .map(|file| {
            if file.file_key.is_empty()
                || !keys.insert(&file.file_key)
                || !paths.insert(&file.logical_path)
                || file
                    .logical_path
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
                || file.logical_path.contains('\\')
                || file.logical_path.chars().any(char::is_control)
            {
                return Err(Error::Configuration("file manifest"));
            }
            Ok(dto::TransferFileInput {
                file_key: file.file_key.clone(),
                logical_path: file.logical_path.clone(),
                size_bytes: dto::UnsignedString(file.size.to_string()),
            })
        })
        .collect()
}
fn manifest(transfer: &dto::Transfer, files: &[UploadFile]) -> Result<()> {
    let expected = inputs(files)?;
    if transfer.chunk_bytes != serde_json::json!(CHUNK_BYTES)
        || transfer.files.len() != expected.len()
    {
        return Err(protocol());
    }
    let mut index = 0u64;
    for (input, file) in expected.iter().zip(&transfer.files) {
        let size = number(&input.size_bytes)?;
        let count = size.div_ceil(CHUNK_BYTES);
        if input.file_key != file.file_key
            || input.logical_path != file.logical_path
            || input.size_bytes != file.size_bytes
            || number(&file.first_chunk_index)? != index
            || number(&file.chunk_count)? != count
        {
            return Err(protocol());
        }
        index = index.checked_add(count).ok_or_else(protocol)?;
    }
    if !matches!(
        transfer.state,
        dto::TransferState::Created
            | dto::TransferState::Uploading
            | dto::TransferState::Staged
            | dto::TransferState::Committed
    ) {
        return Err(Error::TransferUnavailable(transfer.state.clone()));
    }
    Ok(())
}
fn result(operation: dto::OperationResult, published: bool) -> Result<dto::Transfer> {
    let dto::OperationResult::Transfer { value } = operation else {
        return Err(protocol());
    };
    if published
        && (value.state != dto::TransferState::Committed || value.published_resources.is_empty())
    {
        return Err(protocol());
    }
    Ok(*value)
}
fn limits(options: &TransferOptions) -> Result<()> {
    if !(1..=1_000_000).contains(&options.max_resume_chunks)
        || options.wait.timeout.is_zero()
        || options.wait.timeout > std::time::Duration::from_secs(86400)
        || options.wait.poll_interval.is_zero()
    {
        return Err(Error::Configuration("transfer limits"));
    }
    Ok(())
}

impl Client {
    pub async fn upload_files(
        &self,
        target: dto::TransferTarget,
        files: Vec<UploadFile>,
        create: &MutationOptions,
        finalize: &MutationOptions,
        options: &TransferOptions,
    ) -> Result<dto::Transfer> {
        limits(options)?;
        let request = dto::CreateTransferRequest {
            target,
            files: inputs(&files)?,
        };
        let accepted = self.create_transfer(&request, create).await?;
        let transfer = result(
            self.wait_operation(&accepted.id.0, &options.wait).await?,
            false,
        )?;
        self.resume_upload(&transfer.id.0, files, finalize, options)
            .await
    }
    pub async fn resume_upload(
        &self,
        transfer_id: &str,
        mut files: Vec<UploadFile>,
        finalize: &MutationOptions,
        options: &TransferOptions,
    ) -> Result<dto::Transfer> {
        limits(options)?;
        inputs(&files)?;
        let transfer = self.get_transfer(transfer_id).await?;
        manifest(&transfer, &files)?;
        if transfer.state == dto::TransferState::Committed {
            if transfer.published_resources.is_empty() {
                return Err(protocol());
            }
            return Ok(transfer);
        }
        let client = self.clone();
        let id = transfer_id.to_owned();
        let mut pages = Pager::new(
            PaginationOptions {
                max_pages: options.max_resume_chunks.saturating_add(1).min(100_000),
                ..PaginationOptions::default()
            },
            move |cursor, limit| {
                let client = client.clone();
                let id = id.clone();
                async move {
                    client
                        .list_transfer_chunks(
                            &id,
                            &crate::ListTransferChunksOptions {
                                cursor,
                                limit: Some(limit),
                            },
                        )
                        .await
                }
            },
        )?;
        let mut received = BTreeMap::new();
        while let Some(chunk) = pages.next().await? {
            if received.len() >= options.max_resume_chunks
                || received.insert(number(&chunk.index)?, chunk).is_some()
            {
                return Err(protocol());
            }
        }
        let mut checksums = Vec::with_capacity(files.len());
        for (source, file) in files.iter_mut().zip(&transfer.files) {
            let size = number(&file.size_bytes)?;
            let first = number(&file.first_chunk_index)?;
            let mut digest = Sha256::new();
            for local in 0..number(&file.chunk_count)? {
                let offset = local.checked_mul(CHUNK_BYTES).ok_or_else(protocol)?;
                let index = first.checked_add(local).ok_or_else(protocol)?;
                let length = CHUNK_BYTES.min(size.checked_sub(offset).ok_or_else(protocol)?);
                let mut bytes = vec![0; length as usize];
                source
                    .reader
                    .read_exact(&mut bytes)
                    .await
                    .map_err(|_| Error::InvalidChunk)?;
                digest.update(&bytes);
                let checksum = format!("{:x}", Sha256::digest(&bytes));
                if let Some(chunk) = received.remove(&index) {
                    if chunk.file_key != file.file_key
                        || number(&chunk.file_offset_bytes)? != offset
                        || number(&chunk.size_bytes)? != length
                    {
                        return Err(protocol());
                    }
                    if chunk.sha256 != checksum {
                        return Err(Error::ChecksumMismatch {
                            file_key: file.file_key.clone(),
                            index: Some(index),
                        });
                    }
                } else {
                    self.put_transfer_chunk(
                        transfer_id,
                        &index.to_string(),
                        Box::pin(std::io::Cursor::new(bytes)),
                        length,
                        &checksum,
                    )
                    .await?;
                }
            }
            if source
                .reader
                .read(&mut [0])
                .await
                .map_err(|_| Error::InvalidChunk)?
                != 0
            {
                return Err(Error::InvalidChunk);
            }
            let sha256 = format!("{:x}", digest.finalize());
            if matches!(&file.sha256,Presence::Present(expected) if *expected!=sha256) {
                return Err(Error::ChecksumMismatch {
                    file_key: file.file_key.clone(),
                    index: None,
                });
            }
            checksums.push(dto::FinalizeTransferRequestFileChecksumsItem {
                file_key: file.file_key.clone(),
                sha256,
            });
        }
        if !received.is_empty() {
            return Err(protocol());
        }
        let mutation = ConditionalMutationOptions {
            idempotency_key: finalize.idempotency_key.clone(),
            if_match: format!("\"{}\"", transfer.revision.0),
        };
        let request = dto::FinalizeTransferRequest {
            manifest_revision: transfer.revision,
            file_checksums: checksums,
        };
        let accepted = self
            .finalize_transfer(transfer_id, &request, &mutation)
            .await?;
        result(
            self.wait_operation(&accepted.id.0, &options.wait).await?,
            true,
        )
    }
}
