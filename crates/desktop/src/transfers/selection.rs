use super::{OpenSelection, Selection, Selections};
use crate::{Error, credentials::SecretStore, transport::NativeClient};
use openmis_ui::transfers::{relative_path, staging::LocalFile};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
impl Selections {
    pub fn approve_files(
        &mut self,
        paths: &[PathBuf],
        directory: bool,
    ) -> Result<Vec<Selection>, Error> {
        if paths.is_empty() || paths.len() > 10_000 || (directory && paths.len() != 1) {
            return Err(Error::Capacity);
        }
        let directory_root = if directory {
            use std::os::unix::fs::OpenOptionsExt;
            Some((
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(
                        (rustix::fs::OFlags::DIRECTORY
                            | rustix::fs::OFlags::NOFOLLOW
                            | rustix::fs::OFlags::CLOEXEC)
                            .bits() as i32,
                    )
                    .open(&paths[0])
                    .map_err(|_| Error::FileUnavailable)?,
                paths[0].clone(),
            ))
        } else {
            None
        };
        let paths = if directory {
            directory_files(&paths[0])?
        } else {
            paths
                .iter()
                .map(|p| {
                    Ok((
                        p.clone(),
                        p.file_name()
                            .and_then(|v| v.to_str())
                            .ok_or(Error::FileUnavailable)?
                            .to_owned(),
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?
        };
        let mut names = BTreeSet::new();
        if paths.is_empty()
            || paths
                .iter()
                .any(|(_, name)| !relative_path(name) || !names.insert(name.clone()))
        {
            return Err(Error::FileUnavailable);
        }
        let mut staged = Selections::new(paths.len());
        let mut result = Vec::new();
        for (path, name) in paths {
            let mut selected = if let Some((root, prefix)) = &directory_root {
                use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
                let relative = path.strip_prefix(prefix).map_err(|_| Error::Forbidden)?;
                let file = openat2(
                    root,
                    relative,
                    OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                    ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
                )
                .map_err(|_| Error::FileUnavailable)?;
                staged.insert_upload(file.into(), name.clone())?
            } else {
                staged.approve_upload(&path)?
            };
            selected.name = name.clone();
            if let Some(OpenSelection::Upload { path, .. }) = staged.files.get_mut(&selected.handle)
            {
                *path = name;
            }
            result.push(selected);
        }
        if self
            .files
            .values()
            .filter(|s| matches!(s, OpenSelection::Download { .. }))
            .count()
            + staged.files.len()
            > self.limit
        {
            return Err(Error::Capacity);
        }
        self.files
            .retain(|_, selection| matches!(selection, OpenSelection::Download { .. }));
        self.files.append(&mut staged.files);
        Ok(result)
    }
    pub(crate) fn upload_files(&self, handles: &[String]) -> Result<Vec<LocalFile>, Error> {
        let mut unique = BTreeSet::new();
        if handles.is_empty() || handles.len() > self.limit {
            return Err(Error::Capacity);
        }
        handles
            .iter()
            .map(|handle| {
                if !unique.insert(handle) {
                    return Err(Error::Forbidden);
                }
                let Some(OpenSelection::Upload { path, size, .. }) = self.files.get(handle) else {
                    return Err(Error::Forbidden);
                };
                Ok(LocalFile {
                    id: handle.clone(),
                    path: path.clone(),
                    size: *size,
                })
            })
            .collect()
    }
}
fn directory_files(root: &Path) -> Result<Vec<(PathBuf, String)>, Error> {
    if !root.is_absolute() || !std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err(Error::FileUnavailable);
    }
    let parent = root.parent().ok_or(Error::FileUnavailable)?;
    let mut pending = vec![root.to_owned()];
    let mut files = vec![];
    let mut visited = 0;
    while let Some(directory) = pending.pop() {
        visited += 1;
        if visited > 100_000 {
            return Err(Error::Capacity);
        }
        for entry in std::fs::read_dir(directory).map_err(|_| Error::FileUnavailable)? {
            let entry = entry.map_err(|_| Error::FileUnavailable)?;
            let kind = entry.file_type().map_err(|_| Error::FileUnavailable)?;
            if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) {
                return Err(Error::FileUnavailable);
            }
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
                if pending.len() > 100_000 {
                    return Err(Error::Capacity);
                }
            } else {
                let name = path
                    .strip_prefix(parent)
                    .ok()
                    .and_then(|p| p.to_str())
                    .ok_or(Error::FileUnavailable)?
                    .to_owned();
                files.push((path, name));
                if files.len() > 10_000 {
                    return Err(Error::Capacity);
                }
            }
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(files)
}
impl<S: SecretStore + 'static> NativeClient<S> {
    /// Only call with paths returned by the trusted native dialog.
    pub async fn approve_files(
        &self,
        paths: Vec<PathBuf>,
        directory: bool,
    ) -> Result<Vec<Selection>, Error> {
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        let selections = self.selections.clone();
        let result = tokio::task::spawn_blocking(move || {
            selections
                .lock()
                .map_err(|_| Error::Configuration)?
                .approve_files(&paths, directory)
        })
        .await
        .map_err(|_| Error::Configuration)??;
        if !self.is_active() {
            self.selections
                .lock()
                .map_err(|_| Error::Configuration)?
                .clear();
            return Err(Error::SessionExpired);
        }
        Ok(result)
    }
    /// Only call with a destination approved by the trusted native save dialog.
    pub async fn approve_destination(&self, path: PathBuf) -> Result<Selection, Error> {
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        let selections = self.selections.clone();
        let result = tokio::task::spawn_blocking(move || {
            selections
                .lock()
                .map_err(|_| Error::Configuration)?
                .approve_download(&path)
        })
        .await
        .map_err(|_| Error::Configuration)??;
        if !self.is_active() {
            self.selections
                .lock()
                .map_err(|_| Error::Configuration)?
                .clear();
            return Err(Error::SessionExpired);
        }
        Ok(result)
    }
    pub fn discard_selection(&self, handle: &str) -> Result<(), Error> {
        self.selections
            .lock()
            .map_err(|_| Error::Configuration)?
            .discard(handle)
    }
}
