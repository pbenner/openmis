//! Directory-descriptor anchored I/O. Mutation paths never follow symlinks or
//! traverse outside a configured root; native share mappings are adapter inputs.
use super::{
    StorageError, StorageSettings,
    manifest::{Artifact, Binding, DirectoryIdentity, Kind, StagedContent, StorageVersion, path},
};
use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Mode, OFlags, ResolveFlags},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

fn io(error: rustix::io::Errno) -> StorageError {
    match error {
        rustix::io::Errno::LOOP | rustix::io::Errno::XDEV => StorageError::UnsafePath,
        rustix::io::Errno::NOSYS | rustix::io::Errno::NOTSUP => StorageError::UnsupportedLayout,
        _ => StorageError::Unavailable,
    }
}
pub(crate) fn identity_at(path: &Path) -> Result<DirectoryIdentity, StorageError> {
    if !path.is_absolute() {
        return Err(StorageError::Invalid);
    }
    let fd = fs::openat(
        fs::CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io)?;
    Ok(DirectoryIdentity {
        filesystem: fs::fstatvfs(&fd).map_err(io)?.f_fsid,
        inode: fs::fstat(&fd).map_err(io)?.st_ino,
    })
}
#[derive(Clone)]
pub(crate) struct Directory {
    pub fd: Arc<OwnedFd>,
    pub identity: DirectoryIdentity,
    pub mount: u64,
}
pub(crate) struct Roots {
    pub native: Directory,
    pub state: Directory,
    pub staging: Directory,
}
impl Directory {
    pub(crate) fn open_read_root(path: &Path) -> Result<Self, StorageError> {
        if !path.is_absolute() {
            return Err(StorageError::Invalid);
        }
        let canonical = path.canonicalize().map_err(|_| StorageError::Unavailable)?;
        let fd = fs::openat(
            fs::CWD,
            canonical,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io)?;
        fs::accessat(
            &fd,
            ".",
            fs::Access::READ_OK | fs::Access::EXEC_OK,
            AtFlags::EACCESS,
        )
        .map_err(io)?;
        Self::from_fd(fd)
    }
    fn from_fd(fd: OwnedFd) -> Result<Self, StorageError> {
        let stat = fs::fstat(&fd).map_err(io)?;
        let filesystem = fs::fstatvfs(&fd).map_err(io)?.f_fsid;
        let mount = fs::statx(&fd, "", AtFlags::EMPTY_PATH, fs::StatxFlags::MNT_ID).map_err(io)?;
        if mount.stx_mask & fs::StatxFlags::MNT_ID.bits() == 0 {
            return Err(StorageError::UnsupportedLayout);
        }
        Ok(Self {
            fd: Arc::new(fd),
            identity: DirectoryIdentity {
                filesystem,
                inode: stat.st_ino,
            },
            mount: mount.stx_mnt_id,
        })
    }
    fn open_root(path: &Path, owned: bool) -> Result<(Self, PathBuf), StorageError> {
        if !path.is_absolute() {
            return Err(StorageError::Invalid);
        }
        let canonical = path.canonicalize().map_err(|_| StorageError::Unavailable)?;
        let fd = fs::openat(
            fs::CWD,
            &canonical,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io)?;
        let stat = fs::fstat(&fd).map_err(io)?;
        if owned
            && (stat.st_uid != rustix::process::geteuid().as_raw() || stat.st_mode & 0o077 != 0)
        {
            return Err(StorageError::UnsafePath);
        }
        fs::accessat(
            &fd,
            ".",
            fs::Access::READ_OK | fs::Access::WRITE_OK | fs::Access::EXEC_OK,
            AtFlags::EACCESS,
        )
        .map_err(io)?;
        Ok((Self::from_fd(fd)?, canonical))
    }
    pub fn file(&self, name: &str, flags: OFlags, mode: Mode) -> Result<File, StorageError> {
        path(name)?;
        let fd = fs::openat2(
            &*self.fd,
            name,
            flags | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            mode,
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
        )
        .map_err(io)?;
        Ok(File::from(fd))
    }
    pub fn parent(&self, name: &str) -> Result<(OwnedFd, String), StorageError> {
        path(name)?;
        let (parent, leaf) = name.rsplit_once('/').unwrap_or((".", name));
        let fd = fs::openat2(
            &*self.fd,
            parent,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
        )
        .map_err(io)?;
        let mount = fs::statx(&fd, "", AtFlags::EMPTY_PATH, fs::StatxFlags::MNT_ID).map_err(io)?;
        if mount.stx_mnt_id != self.mount {
            return Err(StorageError::UnsupportedLayout);
        }
        Ok((fd, leaf.into()))
    }
    /// Read a native subdirectory beneath the anchored root. Native data need
    /// not use the private ownership/mode required for journal directories.
    pub fn read_directory(&self, name: &str) -> Result<Self, StorageError> {
        let file = self.file(name, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
        Self::from_fd(file.into())
    }
    pub fn directory(&self, name: &str, create: bool) -> Result<Self, StorageError> {
        if name.contains('/') {
            return Err(StorageError::UnsafePath);
        }
        path(name)?;
        if create {
            match fs::mkdirat(&*self.fd, name, Mode::from_raw_mode(0o700)) {
                Ok(()) => self.sync()?,
                Err(rustix::io::Errno::EXIST) => {}
                Err(e) => return Err(io(e)),
            }
        }
        let file = self.file(name, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
        let directory = Self::from_fd(file.into())?;
        let stat = fs::fstat(&*directory.fd).map_err(io)?;
        if stat.st_uid != rustix::process::geteuid().as_raw() || stat.st_mode & 0o077 != 0 {
            return Err(StorageError::UnsafePath);
        }
        Ok(directory)
    }
    pub fn sync(&self) -> Result<(), StorageError> {
        fs::fsync(&*self.fd).map_err(io)
    }
    pub fn version(
        &self,
        name: &str,
        hash: bool,
        max: u64,
    ) -> Result<Option<StorageVersion>, StorageError> {
        path(name)?;
        let fd = match fs::openat2(
            &*self.fd,
            name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
        ) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(e) => return Err(io(e)),
        };
        let mount = fs::statx(&fd, "", AtFlags::EMPTY_PATH, fs::StatxFlags::MNT_ID).map_err(io)?;
        if mount.stx_mnt_id != self.mount {
            return Err(StorageError::UnsupportedLayout);
        }
        let mut file = File::from(fd);
        let mut version = version(&file, max)?;
        if hash && version.kind == Kind::File {
            let mut digest = Sha256::new();
            let mut buffer = [0u8; 65536];
            let mut bytes = 0u64;
            loop {
                let count = file
                    .read(&mut buffer)
                    .map_err(|_| StorageError::Unavailable)?;
                if count == 0 {
                    break;
                }
                bytes += count as u64;
                if bytes > max {
                    return Err(StorageError::Capacity);
                }
                digest.update(&buffer[..count]);
            }
            if bytes != version.size || !version.same_metadata(&self::version(&file, max)?) {
                return Err(StorageError::Conflict);
            }
            version.digest = Some(format!("{:x}", digest.finalize()));
        }
        Ok(Some(version))
    }
    pub fn require(
        &self,
        name: &str,
        expected: &StorageVersion,
        hash: bool,
        max: u64,
    ) -> Result<(), StorageError> {
        let actual = self
            .version(name, hash, max)?
            .ok_or(StorageError::IntegrityIncident)?;
        if !actual.same_metadata(expected) || (hash && actual.digest != expected.digest) {
            return Err(StorageError::IntegrityIncident);
        }
        Ok(())
    }
    pub fn set_attributes(
        &self,
        name: &str,
        expected: &StorageVersion,
    ) -> Result<(), StorageError> {
        let file = self.file(name, OFlags::RDONLY, Mode::empty())?;
        let actual = version(&file, u64::MAX)?;
        if !actual.same_object(expected) || expected.uid != rustix::process::geteuid().as_raw() {
            return Err(StorageError::IntegrityIncident);
        }
        fs::fchown(
            &file,
            None,
            Some(rustix::process::Gid::from_raw(expected.gid)),
        )
        .map_err(io)?;
        fs::fchmod(&file, Mode::from_raw_mode(expected.mode)).map_err(io)?;
        file.sync_all().map_err(|_| StorageError::Unavailable)
    }
    pub fn move_to(&self, source: &str, to: &Self, target: &str) -> Result<(), StorageError> {
        let (from_parent, from_name) = self.parent(source)?;
        let (to_parent, to_name) = to.parent(target)?;
        fs::renameat_with(
            &from_parent,
            from_name,
            &to_parent,
            to_name,
            fs::RenameFlags::NOREPLACE,
        )
        .map_err(io)?;
        fs::fsync(&from_parent).map_err(io)?;
        fs::fsync(&to_parent).map_err(io)
    }
    pub fn remove(&self, name: &str, expected: &StorageVersion) -> Result<(), StorageError> {
        match self.version(name, false, u64::MAX)? {
            None => return Ok(()),
            Some(actual) if !actual.same_object(expected) => {
                return Err(StorageError::IntegrityIncident);
            }
            _ => {}
        }
        let (parent, leaf) = self.parent(name)?;
        fs::unlinkat(
            &parent,
            leaf,
            if expected.kind == Kind::Directory {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            },
        )
        .map_err(io)?;
        fs::fsync(&parent).map_err(io)
    }
    pub fn remove_empty_directory(&self, name: &str) -> Result<(), StorageError> {
        let (parent, leaf) = self.parent(name)?;
        match fs::unlinkat(&parent, leaf, AtFlags::REMOVEDIR) {
            Ok(()) => fs::fsync(&parent).map_err(io),
            Err(rustix::io::Errno::NOENT) => Ok(()),
            Err(e) => Err(io(e)),
        }
    }
    pub fn lock(&self) -> Result<File, StorageError> {
        let file = self.file(
            "lock",
            OFlags::RDWR | OFlags::CREATE,
            Mode::from_raw_mode(0o600),
        )?;
        if !file
            .metadata()
            .map_err(|_| StorageError::Unavailable)?
            .is_file()
        {
            return Err(StorageError::UnsafePath);
        }
        fs::flock(&file, fs::FlockOperation::NonBlockingLockExclusive).map_err(|error| {
            if error == rustix::io::Errno::WOULDBLOCK {
                StorageError::Busy
            } else {
                io(error)
            }
        })?;
        Ok(file)
    }
    pub fn read_json(&self, name: &str) -> Result<Option<serde_json::Value>, StorageError> {
        if self.version(name, false, 4_194_304)?.is_none() {
            return Ok(None);
        }
        let file = self.file(name, OFlags::RDONLY, Mode::empty())?;
        let mut data = Vec::new();
        file.take(4_194_305)
            .read_to_end(&mut data)
            .map_err(|_| StorageError::Unavailable)?;
        if data.len() > 4_194_304 {
            return Err(StorageError::Capacity);
        }
        serde_json::from_slice(&data)
            .map(Some)
            .map_err(|_| StorageError::IntegrityIncident)
    }
    pub fn immutable_json(
        &self,
        name: &str,
        value: &serde_json::Value,
    ) -> Result<(), StorageError> {
        if let Some(old) = self.read_json(name)? {
            return if old == *value {
                Ok(())
            } else {
                Err(StorageError::IntegrityIncident)
            };
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let data = serde_json::to_vec(value).map_err(|_| StorageError::Invalid)?;
        if data.len() > 4_194_304 {
            return Err(StorageError::Capacity);
        }
        for _ in 0..1024 {
            let temporary = format!(
                ".part-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let fd = match fs::openat(
                &*self.fd,
                temporary.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            ) {
                Ok(fd) => fd,
                Err(rustix::io::Errno::EXIST) => continue,
                Err(e) => return Err(io(e)),
            };
            let mut file = File::from(fd);
            file.write_all(&data)
                .map_err(|_| StorageError::Unavailable)?;
            file.sync_all().map_err(|_| StorageError::Unavailable)?;
            self.move_to(&temporary, self, name)?;
            return Ok(());
        }
        Err(StorageError::Capacity)
    }
}
fn version(file: &File, max: u64) -> Result<StorageVersion, StorageError> {
    version_inner(file, max, false)
}
pub(crate) fn pinned_version(file: &File, max: u64) -> Result<StorageVersion, StorageError> {
    version_inner(file, max, true)
}
fn version_inner(
    file: &File,
    max: u64,
    allow_unlinked: bool,
) -> Result<StorageVersion, StorageError> {
    let m = file.metadata().map_err(|_| StorageError::Unavailable)?;
    let kind = if m.is_file() {
        Kind::File
    } else if m.is_dir() {
        Kind::Directory
    } else {
        return Err(StorageError::UnsafePath);
    };
    if kind == Kind::File && (m.nlink() > 1 || (m.nlink() == 0 && !allow_unlinked)) {
        return Err(StorageError::UnsupportedLayout);
    }
    // This profile preserves POSIX owner/group/mode. Refuse extended metadata
    // (including ACLs) instead of silently losing it during a replacement.
    match fs::flistxattr_query(file) {
        Ok(0) | Err(rustix::io::Errno::NOTSUP) => {}
        Ok(_) => return Err(StorageError::UnsupportedLayout),
        Err(error) => return Err(io(error)),
    }
    if kind == Kind::File && m.len() > max {
        return Err(StorageError::Capacity);
    }
    if m.mode() & 0o7000 != 0 {
        return Err(StorageError::UnsupportedLayout);
    }
    let filesystem = fs::fstatvfs(file).map_err(io)?.f_fsid;
    Ok(StorageVersion {
        kind,
        filesystem,
        inode: m.ino(),
        size: if kind == Kind::File { m.len() } else { 0 },
        digest: None,
        uid: m.uid(),
        gid: m.gid(),
        mode: m.mode() & 0o777,
        modified_seconds: if kind == Kind::File { m.mtime() } else { 0 },
        modified_nanos: if kind == Kind::File {
            m.mtime_nsec()
        } else {
            0
        },
    })
}
impl Roots {
    /// Ordered descriptor leases bridge precondition inspection and durable claim
    /// admission. Siblings share ancestor locks; parent moves conflict with children.
    pub fn leases(&self, claims: &BTreeMap<String, bool>) -> Result<Vec<File>, StorageError> {
        let directory = self.state.directory("leases", true)?;
        let mut leases = Vec::with_capacity(claims.len());
        for (path, exclusive) in claims {
            let key = format!("{:x}", Sha256::digest(path.as_bytes()));
            let file = directory.file(
                &key,
                OFlags::RDWR | OFlags::CREATE,
                Mode::from_raw_mode(0o600),
            )?;
            if !file
                .metadata()
                .map_err(|_| StorageError::Unavailable)?
                .is_file()
            {
                return Err(StorageError::UnsafePath);
            }
            fs::flock(
                &file,
                if *exclusive {
                    fs::FlockOperation::NonBlockingLockExclusive
                } else {
                    fs::FlockOperation::NonBlockingLockShared
                },
            )
            .map_err(|error| {
                if error == rustix::io::Errno::WOULDBLOCK {
                    StorageError::Busy
                } else {
                    io(error)
                }
            })?;
            leases.push(file);
        }
        Ok(leases)
    }
    pub fn open(settings: &StorageSettings) -> Result<Self, StorageError> {
        let (native, native_path) = Directory::open_root(&settings.committed_root, false)?;
        let (state, state_path) = Directory::open_root(&settings.state_root, true)?;
        let (staging, stage_path) = Directory::open_root(&settings.staging_root, true)?;
        let paths = [&native_path, &state_path, &stage_path];
        for (i, p) in paths.iter().enumerate() {
            if paths
                .iter()
                .skip(i + 1)
                .any(|q| p.starts_with(q) || q.starts_with(p))
            {
                return Err(StorageError::UnsafePath);
            }
        }
        if native.mount != staging.mount {
            return Err(StorageError::UnsupportedLayout);
        }
        Ok(Self {
            native,
            state,
            staging,
        })
    }
    pub fn binding(&self, resource: &str, installation: &str) -> Binding {
        Binding {
            resource: resource.into(),
            installation: installation.into(),
            native: self.native.identity.clone(),
            state: self.state.identity.clone(),
            staging: self.staging.identity.clone(),
        }
    }
    pub fn stage_file<R: Read>(
        &self,
        id: &str,
        mut reader: R,
        settings: &StorageSettings,
    ) -> Result<StagedContent, StorageError> {
        let mut file = self.staging.file(
            id,
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL,
            Mode::from_raw_mode(0o600),
        )?;
        let result = (|| {
            let mut digest = Sha256::new();
            let mut bytes = 0u64;
            let mut buffer = [0u8; 65536];
            loop {
                let count = reader
                    .read(&mut buffer)
                    .map_err(|_| StorageError::Unavailable)?;
                if count == 0 {
                    break;
                }
                bytes += count as u64;
                if bytes > settings.max_file_bytes {
                    return Err(StorageError::Capacity);
                }
                file.write_all(&buffer[..count])
                    .map_err(|_| StorageError::Unavailable)?;
                digest.update(&buffer[..count]);
            }
            fs::fchown(
                &file,
                None,
                Some(rustix::process::Gid::from_raw(settings.owner_gid)),
            )
            .map_err(io)?;
            fs::fchmod(&file, Mode::from_raw_mode(settings.new_file_mode)).map_err(io)?;
            file.sync_all().map_err(|_| StorageError::Unavailable)?;
            self.staging.sync()?;
            let mut version = version(&file, settings.max_file_bytes)?;
            version.digest = Some(format!("{:x}", digest.finalize()));
            Ok(StagedContent(Artifact {
                id: id.into(),
                version,
            }))
        })();
        if result.is_err() {
            // This fresh exclusive object has never been exposed as an artifact.
            // Clean partial reads/writes as well as over-budget payloads.
            drop(file);
            fs::unlinkat(&*self.staging.fd, id, AtFlags::empty()).map_err(io)?;
            self.staging.sync()?;
        }
        result
    }
    pub fn stage_directory(
        &self,
        id: &str,
        settings: &StorageSettings,
    ) -> Result<Artifact, StorageError> {
        path(id)?;
        if id.contains('/') {
            return Err(StorageError::UnsafePath);
        }
        fs::mkdirat(&*self.staging.fd, id, Mode::from_raw_mode(0o700)).map_err(io)?;
        let file = self
            .staging
            .file(id, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
        fs::fchown(
            &file,
            None,
            Some(rustix::process::Gid::from_raw(settings.owner_gid)),
        )
        .map_err(io)?;
        fs::fchmod(&file, Mode::from_raw_mode(settings.new_directory_mode)).map_err(io)?;
        file.sync_all().map_err(|_| StorageError::Unavailable)?;
        self.staging.sync()?;
        Ok(Artifact {
            id: id.into(),
            version: version(&file, settings.max_file_bytes)?,
        })
    }
}
