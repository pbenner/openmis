use super::{StagedFile, StorageError};
use crate::storage_participant::{
    filesystem::{self, Directory},
    manifest::{Kind, StorageVersion},
};
use rustix::fs::{Mode, OFlags};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
};
struct OpenPart {
    file: File,
    before: StorageVersion,
    reference: StagedFile,
    digest: Sha256,
    read: u64,
}
pub(super) struct Reader<I> {
    root: Directory,
    parts: I,
    current: Option<OpenPart>,
}
impl<I: Iterator<Item = Result<StagedFile, StorageError>>> Reader<I> {
    pub(super) fn new(root: Directory, parts: I) -> Self {
        Self {
            root,
            parts,
            current: None,
        }
    }
    fn next_part(&mut self) -> Result<bool, StorageError> {
        let Some(reference) = self.parts.next() else {
            return Ok(false);
        };
        let reference = reference?;
        reference.validate()?;
        let file = self
            .root
            .file(&reference.token, OFlags::RDONLY, Mode::empty())?;
        let before = filesystem::pinned_version(&file, reference.size_bytes)?;
        if before.kind != Kind::File || before.size != reference.size_bytes {
            return Err(StorageError::Conflict);
        }
        self.current = Some(OpenPart {
            file,
            before,
            reference,
            digest: Sha256::new(),
            read: 0,
        });
        Ok(true)
    }
}
impl<I: Iterator<Item = Result<StagedFile, StorageError>>> Read for Reader<I> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if self.current.is_none() && !self.next_part().map_err(io::Error::other)? {
                return Ok(0);
            }
            let part = self.current.as_mut().expect("Opened part");
            let count = part.file.read(buffer)?;
            part.read = part
                .read
                .checked_add(count as u64)
                .ok_or_else(|| io::Error::other(StorageError::Capacity))?;
            if part.read > part.reference.size_bytes {
                return Err(io::Error::other(StorageError::Conflict));
            }
            if count != 0 {
                part.digest.update(&buffer[..count]);
                return Ok(count);
            }
            let part = self.current.take().expect("Finished part");
            let after = filesystem::pinned_version(&part.file, part.reference.size_bytes)
                .map_err(io::Error::other)?;
            if part.read != part.reference.size_bytes
                || !part.before.same_metadata(&after)
                || format!("{:x}", part.digest.finalize()) != part.reference.sha256
            {
                return Err(io::Error::other(StorageError::Conflict));
            }
        }
    }
}
