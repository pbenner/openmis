//! Immutable logical upload inventories. No per-chunk allocation, filesystem,
//! clock, authorization or publication side effects belong to these rules.
mod state;
use serde::{Deserialize, Serialize};
pub use state::{Event, State};
use std::collections::BTreeSet;

/// The public transfer protocol fixes 8 MiB chunks for every client.
pub const CHUNK_BYTES: u64 = 8_388_608;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    InvalidPath,
    Duplicate,
    Capacity,
    InvalidChunk,
    InvalidState,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transfer rule: {self:?}")
    }
}
impl std::error::Error for Error {}
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_files: usize,
    pub max_total_bytes: u64,
    pub max_manifest_bytes: usize,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileInput {
    pub file_key: String,
    pub logical_path: String,
    pub size_bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub file_key: String,
    pub logical_path: String,
    pub size_bytes: u64,
    pub first_chunk_index: u64,
    pub chunk_count: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub index: u64,
    pub file_key: String,
    pub file_offset_bytes: u64,
    pub size_bytes: u64,
}
/// Fields cannot be supplied by a deserializer: reloads must rebuild and compare
/// the stored map before trusting it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest {
    files: Vec<File>,
    total_bytes: u64,
    chunk_count: u64,
}
impl Manifest {
    pub fn build(inputs: Vec<FileInput>, limits: Limits) -> Result<Self, Error> {
        if limits.max_files == 0
            || limits.max_files > 10_000
            || limits.max_manifest_bytes == 0
            || inputs.is_empty()
        {
            return Err(Error::Invalid);
        }
        if inputs.len() > limits.max_files {
            return Err(Error::Capacity);
        }
        let mut keys = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut result = Self {
            files: Vec::with_capacity(inputs.len()),
            total_bytes: 0,
            chunk_count: 0,
        };
        let mut bytes = 0usize;
        for input in inputs {
            if crate::files::opaque(&input.file_key).is_err() {
                return Err(Error::Invalid);
            }
            // Relative paths preserve Unicode; reject aliases instead of silently
            // normalizing them. Drive prefixes are also unsafe on desktop clients.
            if input.logical_path.is_empty()
                || input.logical_path.starts_with('/')
                || (input.logical_path.as_bytes().get(1) == Some(&b':')
                    && input.logical_path.as_bytes()[0].is_ascii_alphabetic())
            {
                return Err(Error::InvalidPath);
            }
            crate::files::LogicalPath::parse(&format!("/{}", input.logical_path))
                .map_err(|_| Error::InvalidPath)?;
            if !keys.insert(input.file_key.clone()) || !paths.insert(input.logical_path.clone()) {
                return Err(Error::Duplicate);
            }
            bytes = bytes
                .checked_add(input.file_key.len())
                .and_then(|b| b.checked_add(input.logical_path.len()))
                .and_then(|b| b.checked_add(128))
                .ok_or(Error::Capacity)?;
            if bytes > limits.max_manifest_bytes {
                return Err(Error::Capacity);
            }
            let count = input.size_bytes.div_ceil(CHUNK_BYTES);
            let file = File {
                file_key: input.file_key,
                logical_path: input.logical_path,
                size_bytes: input.size_bytes,
                first_chunk_index: result.chunk_count,
                chunk_count: count,
            };
            result.chunk_count = result
                .chunk_count
                .checked_add(count)
                .ok_or(Error::Capacity)?;
            result.total_bytes = result
                .total_bytes
                .checked_add(file.size_bytes)
                .ok_or(Error::Capacity)?;
            if result.total_bytes > limits.max_total_bytes {
                return Err(Error::Capacity);
            }
            result.files.push(file);
        }
        for path in &paths {
            let mut prefix = path.as_str();
            while let Some((parent, _)) = prefix.rsplit_once('/') {
                if paths.contains(parent) {
                    return Err(Error::Duplicate);
                }
                prefix = parent;
            }
        }
        Ok(result)
    }
    pub fn files(&self) -> &[File] {
        &self.files
    }
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
    pub fn chunk_count(&self) -> u64 {
        self.chunk_count
    }
    pub fn chunk(&self, index: u64) -> Result<Chunk, Error> {
        if index >= self.chunk_count {
            return Err(Error::InvalidChunk);
        }
        // Binary search skips zero-length files sharing a boundary index.
        let end = self.files.partition_point(|f| f.first_chunk_index <= index);
        let file = self.files.get(end - 1).ok_or(Error::InvalidChunk)?;
        let offset = (index - file.first_chunk_index)
            .checked_mul(CHUNK_BYTES)
            .ok_or(Error::Capacity)?;
        Ok(Chunk {
            index,
            file_key: file.file_key.clone(),
            file_offset_bytes: offset,
            size_bytes: (file.size_bytes - offset).min(CHUNK_BYTES),
        })
    }
}
