//! One staging algorithm for browser file slices and native file descriptors.
//! Implementations own I/O; this module owns geometry, resume checks and digests.
use super::{Manifest, number};
use crate::transport::UiError;
use openmis_contracts::{dto, values::Nullable};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, future::Future, pin::Pin};
#[cfg(not(target_arch = "wasm32"))]
pub type Task<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_arch = "wasm32")]
pub type Task<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
#[cfg(not(target_arch = "wasm32"))]
pub trait RuntimeBound: Send + Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + Sync> RuntimeBound for T {}
#[cfg(target_arch = "wasm32")]
pub trait RuntimeBound {}
#[cfg(target_arch = "wasm32")]
impl<T> RuntimeBound for T {}
#[derive(Clone)]
pub struct LocalFile {
    pub id: String,
    pub path: String,
    pub size: u64,
}
pub trait Io: RuntimeBound {
    fn list_chunks(
        &self,
        transfer: String,
        cursor: Option<String>,
    ) -> Task<'_, Result<dto::TransferChunkPage, Failure>>;
    fn read_range(
        &self,
        file: String,
        offset: u64,
        length: u64,
    ) -> Task<'_, Result<Vec<u8>, Failure>>;
    fn put_chunk(
        &self,
        transfer: String,
        index: u64,
        sha256: String,
        bytes: Vec<u8>,
    ) -> Task<'_, Result<(), Failure>>;
    fn active(&self) -> bool;
    fn progress(&self, progress: Progress);
}
#[derive(Clone, Debug)]
pub struct Progress {
    pub phase: &'static str,
    pub path: String,
    pub done: u64,
    pub total: u64,
}
#[derive(Debug)]
pub enum Failure {
    Paused,
    Input(&'static str),
    Transport(UiError),
}
impl From<UiError> for Failure {
    fn from(value: UiError) -> Self {
        Self::Transport(value)
    }
}
impl Failure {
    pub fn message(&self) -> &str {
        match self {
            Self::Paused => {
                "Paused locally. Staged chunks remain available until expiry. Resume by selecting the same files."
            }
            Self::Input(message) => message,
            Self::Transport(error) => error.message(),
        }
    }
}
/// Compress accepted chunks into ranges. Extremely fragmented transfers fall back
/// to safe, idempotent chunk resubmission instead of growing an unbounded index.
#[derive(Default)]
struct Accepted {
    ranges: Vec<(u64, u64)>,
    resend: bool,
}
impl Accepted {
    fn add(&mut self, index: u64) {
        if self.resend {
            return;
        }
        if let Some(last) = self.ranges.last_mut()
            && last.1 == index
        {
            last.1 += 1;
            return;
        }
        if self.ranges.len() == 65_536 {
            self.ranges.clear();
            self.resend = true;
        } else {
            self.ranges.push((index, index + 1));
        }
    }
    fn contains(&self, index: u64) -> bool {
        let i = self.ranges.partition_point(|(_, end)| *end <= index);
        self.ranges
            .get(i)
            .is_some_and(|(start, end)| *start <= index && index < *end)
    }
}
pub async fn upload(
    io: &impl Io,
    transfer: &dto::Transfer,
    selected: &[LocalFile],
) -> Result<dto::FinalizeTransferRequest, Failure> {
    let manifest = Manifest::from_transfer(transfer).map_err(Failure::Input)?;
    let by_path = selected
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect::<BTreeMap<_, _>>();
    if by_path.len() != selected.len() || selected.len() != manifest.files.len() {
        return Err(Failure::Input(
            "Select exactly the files listed in this transfer.",
        ));
    }
    let files = manifest
        .files
        .iter()
        .map(|file| {
            by_path
                .get(file.path.as_str())
                .copied()
                .filter(|f| f.size == file.size)
                .ok_or(Failure::Input(
                    "The selected file paths or sizes differ from the transfer manifest.",
                ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut accepted = Accepted::default();
    let mut cursor = None::<String>;
    let mut previous = None;
    let mut count = 0_u64;
    let mut verified = 0_u64;
    // Do not mutate staging while reading cursor-bound accepted-chunk pages.
    loop {
        if !io.active() {
            return Err(Failure::Paused);
        }
        let page = io
            .list_chunks(transfer.id.0.clone(), cursor.clone())
            .await?;
        if page.items.len() > 25 {
            return Err(Failure::Transport(UiError::Protocol));
        }
        for item in &page.items {
            if !io.active() {
                return Err(Failure::Paused);
            }
            let chunk = manifest.check_received(item).map_err(Failure::Input)?;
            if previous.is_some_and(|i| i >= chunk.index) {
                return Err(Failure::Transport(UiError::Protocol));
            }
            let bytes = io
                .read_range(files[chunk.file_index].id.clone(), chunk.offset, chunk.size)
                .await?;
            if !io.active() {
                return Err(Failure::Paused);
            }
            if format!("{:x}", Sha256::digest(&bytes)) != item.sha256 {
                return Err(Failure::Input(
                    "Selected content differs from an already accepted chunk. Choose the original files or start a new transfer.",
                ));
            }
            previous = Some(chunk.index);
            count += 1;
            verified += chunk.size;
            accepted.add(chunk.index);
            io.progress(Progress {
                phase: "Verifying staged chunks",
                path: files[chunk.file_index].path.clone(),
                done: verified,
                total: manifest.total_bytes,
            });
        }
        match &page.page.next_cursor {
            Nullable::Null if !page.page.has_more => break,
            Nullable::Value(next)
                if page.page.has_more
                    && !page.items.is_empty()
                    && cursor.as_ref() != Some(next) =>
            {
                cursor = Some(next.clone())
            }
            _ => return Err(Failure::Transport(UiError::Protocol)),
        }
    }
    if count != number(&transfer.received_chunks.0).map_err(Failure::Input)? {
        return Err(Failure::Input(
            "Staging changed during resume. Refresh the transfer before continuing.",
        ));
    }
    let mut checksums = Vec::with_capacity(files.len());
    let mut done = 0;
    for (index, file) in files.iter().enumerate() {
        let layout = &manifest.files[index];
        let mut digest = Sha256::new();
        for i in 0..layout.chunks {
            if !io.active() {
                return Err(Failure::Paused);
            }
            let chunk = manifest
                .chunk(layout.first_chunk + i)
                .map_err(Failure::Input)?;
            let bytes = io
                .read_range(file.id.clone(), chunk.offset, chunk.size)
                .await?;
            if !io.active() {
                return Err(Failure::Paused);
            }
            digest.update(&bytes);
            if !accepted.contains(chunk.index) {
                let hash = format!("{:x}", Sha256::digest(&bytes));
                io.put_chunk(transfer.id.0.clone(), chunk.index, hash, bytes)
                    .await?;
            }
            if !io.active() {
                return Err(Failure::Paused);
            }
            done += chunk.size;
            io.progress(Progress {
                phase: "Hashing and staging selected files",
                path: file.path.clone(),
                done,
                total: manifest.total_bytes,
            });
        }
        checksums.push(dto::FinalizeTransferRequestFileChecksumsItem {
            file_key: layout.key.clone(),
            sha256: format!("{:x}", digest.finalize()),
        });
    }
    if !io.active() {
        return Err(Failure::Paused);
    }
    Ok(dto::FinalizeTransferRequest {
        manifest_revision: transfer.revision.clone(),
        file_checksums: checksums,
    })
}
