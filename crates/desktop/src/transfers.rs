//! Only native dialogs may create selections. IPC receives opaque identifiers;
//! streams retain open file descriptors instead of reopening webview paths.
use crate::Error;
use rustix::fs::OFlags;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::SystemTime,
};
pub mod dialogs;
mod download;
pub mod jobs;
mod metadata;
mod selection;
mod upload;
pub use download::DownloadReceipt;

/// The public v1 chunk size. A larger native file never increases buffer size.
pub const CHUNK_BYTES: u64 = 8_388_608;
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    pub handle: String,
    pub name: String,
    pub size_bytes: String,
}
enum OpenSelection {
    Upload {
        file: File,
        path: String,
        size: u64,
        modified: SystemTime,
    },
    Download {
        file: File,
        written: u64,
        path: PathBuf,
        hash: Sha256,
        binding: Option<Box<download::Binding>>,
        modified: SystemTime,
    },
}
pub struct Selections {
    limit: usize,
    files: BTreeMap<String, OpenSelection>,
}
impl Selections {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.min(10_000),
            files: BTreeMap::new(),
        }
    }
    pub fn clear(&mut self) {
        for value in self.files.values() {
            let _ = remove_partial(value);
        }
        self.files.clear();
    }
    fn name(&self, path: &Path) -> Result<String, Error> {
        if self.files.len() >= self.limit {
            return Err(Error::Capacity);
        }
        if !path.is_absolute() {
            return Err(Error::Configuration);
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::FileUnavailable)?;
        if name.is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
            return Err(Error::FileUnavailable);
        }
        Ok(name.into())
    }
    /// Trusted native dialog result, not a command callable from JavaScript.
    pub fn approve_upload(&mut self, path: &Path) -> Result<Selection, Error> {
        let name = self.name(path)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC).bits() as i32)
            .open(path)
            .map_err(|_| Error::FileUnavailable)?;
        self.insert_upload(file, name)
    }
    fn insert_upload(&mut self, file: File, name: String) -> Result<Selection, Error> {
        if self.files.len() >= self.limit {
            return Err(Error::Capacity);
        }
        let info = file.metadata().map_err(|_| Error::FileUnavailable)?;
        if !info.is_file() {
            return Err(Error::FileUnavailable);
        }
        let size = info.len();
        let modified = info.modified().map_err(|_| Error::FileUnavailable)?;
        let handle = uuid::Uuid::new_v4().to_string();
        self.files.insert(
            handle.clone(),
            OpenSelection::Upload {
                file,
                path: name.clone(),
                size,
                modified,
            },
        );
        Ok(Selection {
            handle,
            name,
            size_bytes: size.to_string(),
        })
    }
    /// Saving to an existing path requires choosing another filename. This
    /// prevents an overwrite race between dialog confirmation and opening it.
    pub fn approve_download(&mut self, path: &Path) -> Result<Selection, Error> {
        let name = self.name(path)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
            .open(path)
            .map_err(|_| Error::FileUnavailable)?;
        let handle = uuid::Uuid::new_v4().to_string();
        let modified = file
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|_| Error::FileUnavailable)?;
        self.files.insert(
            handle.clone(),
            OpenSelection::Download {
                file,
                written: 0,
                path: path.to_owned(),
                hash: Sha256::new(),
                binding: None,
                modified,
            },
        );
        Ok(Selection {
            handle,
            name,
            size_bytes: "0".into(),
        })
    }
    pub fn read_range(&mut self, handle: &str, offset: u64, length: u64) -> Result<Vec<u8>, Error> {
        if length > CHUNK_BYTES {
            return Err(Error::Capacity);
        }
        let Some(OpenSelection::Upload {
            file,
            size,
            modified,
            ..
        }) = self.files.get_mut(handle)
        else {
            return Err(Error::Forbidden);
        };
        if offset.checked_add(length).is_none_or(|end| end > *size) {
            return Err(Error::InvalidRange);
        }
        unchanged(file, *size, *modified)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| Error::FileUnavailable)?;
        let mut bytes = vec![0; usize::try_from(length).map_err(|_| Error::Capacity)?];
        file.read_exact(&mut bytes)
            .map_err(|_| Error::FileChanged)?;
        unchanged(file, *size, *modified)?;
        Ok(bytes)
    }
    pub fn write_range(&mut self, handle: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() as u64 > CHUNK_BYTES {
            return Err(Error::Capacity);
        }
        let Some(OpenSelection::Download {
            file,
            written,
            hash,
            modified,
            ..
        }) = self.files.get_mut(handle)
        else {
            return Err(Error::Forbidden);
        };
        if offset != *written {
            return Err(Error::InvalidRange);
        }
        let end = offset
            .checked_add(bytes.len() as u64)
            .ok_or(Error::InvalidRange)?;
        unchanged(file, *written, *modified)?;
        // A failed partial write can safely retry from the last confirmed offset.
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| Error::FileUnavailable)?;
        if file.write_all(bytes).is_err() {
            let _ = file.set_len(offset);
            *modified = file
                .metadata()
                .and_then(|m| m.modified())
                .map_err(|_| Error::FileUnavailable)?;
            return Err(Error::FileUnavailable);
        }
        hash.update(bytes);
        *written = end;
        *modified = file
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|_| Error::FileUnavailable)?;
        Ok(())
    }
    pub fn finish_download(&mut self, handle: &str) -> Result<(), Error> {
        let Some(OpenSelection::Download { file, .. }) = self.files.get(handle) else {
            return Err(Error::Forbidden);
        };
        file.sync_all().map_err(|_| Error::FileUnavailable)?;
        self.files.remove(handle);
        Ok(())
    }
    pub fn discard(&mut self, handle: &str) -> Result<(), Error> {
        let value = self.files.remove(handle).ok_or(Error::Forbidden)?;
        remove_partial(&value)
    }
}
impl Drop for Selections {
    fn drop(&mut self) {
        self.clear();
    }
}
fn remove_partial(value: &OpenSelection) -> Result<(), Error> {
    if let OpenSelection::Download {
        file,
        path,
        written,
        modified,
        ..
    } = value
    {
        unchanged(file, *written, *modified)?;
        let open = file.metadata().map_err(|_| Error::FileUnavailable)?;
        let named = std::fs::symlink_metadata(path).map_err(|_| Error::FileUnavailable)?;
        if !named.is_file() || open.dev() != named.dev() || open.ino() != named.ino() {
            return Err(Error::FileChanged);
        }
        std::fs::remove_file(path).map_err(|_| Error::FileUnavailable)?;
    }
    Ok(())
}
fn unchanged(file: &File, size: u64, modified: SystemTime) -> Result<(), Error> {
    let info = file.metadata().map_err(|_| Error::FileUnavailable)?;
    if info.len() != size || info.modified().map_err(|_| Error::FileUnavailable)? != modified {
        return Err(Error::FileChanged);
    }
    Ok(())
}
