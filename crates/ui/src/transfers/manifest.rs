use openmis_contracts::{dto, values::Presence};
use std::collections::BTreeSet;

/// Fixed public protocol geometry, independently checked against each server manifest.
pub const CHUNK_BYTES: u64 = 8_388_608;
/// Browser File/Blob positions are JavaScript numbers. Reject inexact integers.
pub const MAX_SAFE_BYTES: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub key: String,
    pub path: String,
    pub size: u64,
    pub first_chunk: u64,
    pub chunks: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub files: Vec<File>,
    pub total_bytes: u64,
    pub chunks: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub index: u64,
    pub file_index: usize,
    pub offset: u64,
    pub size: u64,
}
pub fn number(value: &str) -> Result<u64, &'static str> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("The transfer contains an invalid exact byte count.");
    }
    value
        .parse()
        .map_err(|_| "The transfer byte count exceeds this client's supported range.")
}
pub fn digest_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn relative_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() < 4096
        && !value.starts_with('/')
        && !value.contains('\\')
        && !value.chars().any(char::is_control)
        && !(value.as_bytes().get(1) == Some(&b':') && value.as_bytes()[0].is_ascii_alphabetic())
        && !value.split('/').any(|p| matches!(p, "" | "." | ".."))
}
impl Manifest {
    pub fn from_transfer(value: &dto::Transfer) -> Result<Self, &'static str> {
        if value.chunk_bytes.as_u64() != Some(CHUNK_BYTES)
            || value.files.is_empty()
            || value.files.len() > 10_000
        {
            return Err("The server returned an unsupported transfer layout.");
        }
        let mut result = Self {
            files: Vec::with_capacity(value.files.len()),
            total_bytes: 0,
            chunks: 0,
        };
        let mut keys = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut bytes = 0_usize;
        for file in &value.files {
            let size = number(&file.size_bytes.0)?;
            let first = number(&file.first_chunk_index.0)?;
            let chunks = number(&file.chunk_count.0)?;
            if size > MAX_SAFE_BYTES
                || first != result.chunks
                || chunks != size.div_ceil(CHUNK_BYTES)
                || file.file_key.is_empty()
                || file.file_key.len() > 512
                || file.file_key.chars().any(char::is_control)
                || !relative_path(&file.logical_path)
                || !keys.insert(&file.file_key)
                || !paths.insert(file.logical_path.as_str())
                || matches!(&file.sha256,Presence::Present(hash) if !digest_valid(hash))
            {
                return Err(
                    "The server manifest does not describe distinct, safely addressable file chunks.",
                );
            }
            bytes = bytes
                .checked_add(file.file_key.len() + file.logical_path.len() + 128)
                .ok_or("The transfer manifest is too large.")?;
            if bytes > 8_388_608 {
                return Err("The transfer manifest is too large.");
            }
            result.total_bytes = result
                .total_bytes
                .checked_add(size)
                .filter(|n| *n <= MAX_SAFE_BYTES)
                .ok_or("The transfer exceeds the browser's exact byte range.")?;
            result.chunks = result
                .chunks
                .checked_add(chunks)
                .ok_or("The transfer contains too many chunks.")?;
            result.files.push(File {
                key: file.file_key.clone(),
                path: file.logical_path.clone(),
                size,
                first_chunk: first,
                chunks,
            });
        }
        for path in &paths {
            let mut prefix = *path;
            while let Some((parent, _)) = prefix.rsplit_once('/') {
                if paths.contains(parent) {
                    return Err("A selected file conflicts with a directory path.");
                }
                prefix = parent;
            }
        }
        if number(&value.received_chunks.0)? > result.chunks {
            return Err("The reported progress exceeds the manifest.");
        }
        if value.state != dto::TransferState::Committed && !value.published_resources.is_empty() {
            return Err("The transfer exposes content before publication.");
        }
        if value.state == dto::TransferState::Committed {
            use dto::{TransferPublishedResourcesItemKind as Kind, TransferTarget as Target};
            let resources = &value.published_resources;
            let valid = match &value.target {
                Target::DatasetRegistration { .. } => {
                    resources.len() == 1 && resources[0].kind == Kind::Dataset
                }
                Target::EntityFiles { .. } => {
                    resources.len() == value.files.len()
                        && resources.iter().all(|r| r.kind == Kind::EntityFile)
                }
                Target::EntityFileReplacement { file_id, .. } => {
                    resources.len() == 1
                        && resources[0].kind == Kind::EntityFile
                        && resources[0].id == *file_id
                }
            };
            let ids = resources
                .iter()
                .map(|r| r.id.0.as_str())
                .collect::<BTreeSet<_>>();
            if !valid
                || ids.len() != resources.len()
                || !matches!(&value.operation_id,Presence::Present(id) if !id.0.is_empty())
                || value.files.iter().any(|f| f.sha256.is_missing())
                || number(&value.received_chunks.0)? != result.chunks
            {
                return Err(
                    "The published transfer does not include verified checksums and matching result identities.",
                );
            }
        }
        Ok(result)
    }
    pub fn chunk(&self, index: u64) -> Result<Chunk, &'static str> {
        if index >= self.chunks {
            return Err("The chunk is outside the transfer manifest.");
        }
        let file_index = self
            .files
            .partition_point(|f| f.first_chunk + f.chunks <= index);
        let file = self.files.get(file_index).ok_or("The chunk has no file.")?;
        let offset = (index - file.first_chunk)
            .checked_mul(CHUNK_BYTES)
            .ok_or("Invalid chunk offset.")?;
        let size = file
            .size
            .checked_sub(offset)
            .ok_or("Invalid chunk offset.")?
            .min(CHUNK_BYTES);
        Ok(Chunk {
            index,
            file_index,
            offset,
            size,
        })
    }
    pub fn check_received(&self, received: &dto::TransferChunk) -> Result<Chunk, &'static str> {
        let chunk = self.chunk(number(&received.index.0)?)?;
        if received.file_key != self.files[chunk.file_index].key
            || number(&received.file_offset_bytes.0)? != chunk.offset
            || number(&received.size_bytes.0)? != chunk.size
            || !digest_valid(&received.sha256)
        {
            return Err("The received-chunk report does not match the transfer manifest.");
        }
        Ok(chunk)
    }
}
