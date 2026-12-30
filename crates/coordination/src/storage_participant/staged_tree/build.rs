use super::*;
use crate::storage_participant::{Inner, filesystem::Roots, manifest::Kind};
use rustix::fs::{self, Mode, OFlags};
use std::io::Read;

struct Checksummed<R> {
    reader: R,
    crc: crc32fast::Hasher,
}
impl<R: Read> Read for Checksummed<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.reader.read(buffer)?;
        self.crc.update(&buffer[..count]);
        Ok(count)
    }
}
pub(super) fn build(
    inner: &Inner,
    token: &str,
    files: BTreeMap<String, StagedContent>,
    directories: BTreeSet<String>,
    max_entries: usize,
    max_bytes: usize,
) -> Result<StagedTree, StorageError> {
    let artifact = inner.roots.stage_directory(token, &inner.settings)?;
    let private = inner.roots.staging.read_directory(token)?;
    let roots = Roots {
        native: inner.roots.native.clone(),
        state: inner.roots.state.clone(),
        staging: private.clone(),
    };
    // All parent directories precede their children in lexical path order.
    for path in directories {
        let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", &path));
        let parent = if parent.is_empty() {
            private.clone()
        } else {
            private.read_directory(parent)?
        };
        fs::mkdirat(&*parent.fd, leaf, Mode::from_raw_mode(0o700))
            .map_err(|_| StorageError::Unavailable)?;
        let directory = private.read_directory(&path)?;
        fs::fchown(
            &*directory.fd,
            None,
            Some(rustix::process::Gid::from_raw(inner.settings.owner_gid)),
        )
        .map_err(|_| StorageError::Unavailable)?;
        fs::fchmod(
            &*directory.fd,
            Mode::from_raw_mode(inner.settings.new_directory_mode),
        )
        .map_err(|_| StorageError::Unavailable)?;
        directory.sync()?;
        parent.sync()?;
    }
    let mut crc = BTreeMap::new();
    let mut copied = BTreeMap::new();
    for (path, input) in files {
        inner.roots.staging.require(
            &input.0.id,
            &input.0.version,
            false,
            inner.settings.max_file_bytes,
        )?;
        let source = inner
            .roots
            .staging
            .file(&input.0.id, OFlags::RDONLY, Mode::empty())?;
        let mut reader = Checksummed {
            reader: source,
            crc: crc32fast::Hasher::new(),
        };
        let mut limits = inner.settings.clone();
        limits.max_file_bytes = input.0.version.size;
        let output = roots.stage_file(&path, &mut reader, &limits)?;
        if output.0.version.size != input.0.version.size
            || output.0.version.digest != input.0.version.digest
        {
            return Err(StorageError::Conflict);
        }
        inner.roots.staging.require(
            &input.0.id,
            &input.0.version,
            false,
            inner.settings.max_file_bytes,
        )?;
        copied.insert(path.clone(), output.0.version);
        crc.insert(path, reader.crc.finalize() as i32);
    }
    let tree = super::super::ordered::capture(
        &inner.roots.staging,
        token,
        max_entries,
        max_bytes,
        inner.settings.max_file_bytes,
        true,
    )?;
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    for (path, version) in tree.entries().iter().filter(|(_, v)| v.kind == Kind::File) {
        for (index, _) in path.match_indices('/') {
            let size = sizes.entry(path[..index].into()).or_default();
            *size = size
                .checked_add(version.size)
                .ok_or(StorageError::Capacity)?;
        }
    }
    let mut entries = BTreeMap::new();
    for (path, version) in tree.entries() {
        let relative = path
            .strip_prefix(token)
            .ok_or(StorageError::Invalid)?
            .strip_prefix('/')
            .unwrap_or("");
        let directory = version.kind == Kind::Directory;
        let size_bytes = if directory {
            sizes.get(path).copied().unwrap_or(0)
        } else {
            if copied.get(relative) != Some(version) {
                return Err(StorageError::Conflict);
            }
            version.size
        };
        entries.insert(
            relative.into(),
            StagedTreeEntry {
                directory,
                size_bytes,
                modified_unix_millis: tree
                    .modified_unix_millis(path)
                    .ok_or(StorageError::Invalid)?,
                sha256: version.digest.clone(),
                crc32: if directory {
                    None
                } else {
                    Some(*crc.get(relative).ok_or(StorageError::Invalid)?)
                },
            },
        );
    }
    // Sync every directory after its last child was added, deepest first.
    for path in tree.entries().keys().rev() {
        if tree.entries()[path].kind == Kind::Directory {
            inner.roots.staging.read_directory(path)?.sync()?;
        }
    }
    inner.roots.staging.sync()?;
    Ok(StagedTree {
        artifact,
        tree,
        entries,
    })
}
