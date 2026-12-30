use super::*;
use crate::storage_participant::{filesystem::Directory, manifest::Kind};

pub(crate) fn capture(
    root: &Directory,
    path: &str,
    max_entries: usize,
    max_bytes: usize,
    max_file: u64,
    hash: bool,
) -> Result<StorageTree, StorageError> {
    manifest::path(path)?;
    if !(1..=16_384).contains(&max_entries) || !(1..=8_388_608).contains(&max_bytes) {
        return Err(StorageError::Invalid);
    }
    let mut ancestors = BTreeMap::new();
    let mut bytes = path.len();
    for (index, _) in path.match_indices('/') {
        let parent = &path[..index];
        let version = root
            .version(parent, false, max_file)?
            .ok_or(StorageError::Conflict)?;
        if version.kind != Kind::Directory {
            return Err(StorageError::Conflict);
        }
        bytes = bytes
            .checked_add(parent.len() + 256)
            .ok_or(StorageError::Capacity)?;
        if bytes > max_bytes {
            return Err(StorageError::Capacity);
        }
        ancestors.insert(parent.to_owned(), version);
    }
    let mut pending = if root.version(path, false, max_file)?.is_some() {
        vec![path.to_owned()]
    } else {
        Vec::new()
    };
    let mut entries = BTreeMap::new();
    let mut directory_modified_millis = BTreeMap::new();
    while let Some(path) = pending.pop() {
        let version = root
            .version(&path, hash, max_file)?
            .ok_or(StorageError::IntegrityIncident)?;
        bytes = bytes.checked_add(256).ok_or(StorageError::Capacity)?;
        if entries.len() >= max_entries || bytes > max_bytes {
            return Err(StorageError::Capacity);
        }
        if version.kind == Kind::Directory {
            let directory = root.read_directory(&path)?;
            let stat = rustix::fs::fstat(&*directory.fd).map_err(|_| StorageError::Unavailable)?;
            let millis = stat
                .st_mtime
                .checked_mul(1000)
                .and_then(|v| v.checked_add(i64::try_from(stat.st_mtime_nsec / 1_000_000).ok()?))
                .ok_or(StorageError::UnsupportedLayout)?;
            directory_modified_millis.insert(path.clone(), millis);
            let children = rustix::fs::Dir::read_from(&*directory.fd)
                .map_err(|_| StorageError::Unavailable)?;
            for entry in children {
                let entry = entry.map_err(|_| StorageError::Unavailable)?;
                let name = entry
                    .file_name()
                    .to_str()
                    .map_err(|_| StorageError::UnsupportedLayout)?;
                if matches!(name, "." | "..") {
                    continue;
                }
                let child = manifest::path(&format!("{path}/{name}"))?;
                bytes = bytes
                    .checked_add(child.len())
                    .ok_or(StorageError::Capacity)?;
                if entries.len() + pending.len() + 1 >= max_entries || bytes > max_bytes {
                    return Err(StorageError::Capacity);
                }
                pending.push(child);
            }
        }
        entries.insert(path, version);
    }
    if entries.get(path).is_some_and(|v| v.kind != Kind::Directory) {
        return Err(StorageError::Invalid);
    }
    let tree = StorageTree {
        root: path.into(),
        entries,
        ancestors,
        directory_modified_millis,
        max_entries,
        max_bytes,
    };
    if serde_json::to_vec(&tree)
        .map_err(|_| StorageError::Invalid)?
        .len()
        > max_bytes
    {
        return Err(StorageError::Capacity);
    }
    Ok(tree)
}
pub(crate) fn verify(
    root: &Directory,
    expected: &[StorageTree],
    hash: bool,
) -> Result<(), StorageError> {
    verify_ancestors(root, expected)?;
    for tree in expected {
        let actual = capture(
            root,
            &tree.root,
            tree.max_entries,
            tree.max_bytes,
            u64::MAX,
            false,
        )?;
        if actual.entries.len() != tree.entries.len() {
            return Err(StorageError::IntegrityIncident);
        }
        if tree
            .directory_modified_millis
            .iter()
            .any(|(path, time)| actual.directory_modified_millis.get(path) != Some(time))
        {
            return Err(StorageError::IntegrityIncident);
        }
        for (path, old) in &tree.entries {
            if actual
                .entries
                .get(path)
                .is_none_or(|new| !old.same_metadata(new))
            {
                return Err(StorageError::IntegrityIncident);
            }
            if hash {
                root.require(path, old, true, old.size)?;
            }
        }
    }
    Ok(())
}
pub(crate) fn verify_ancestors(
    root: &Directory,
    trees: &[StorageTree],
) -> Result<(), StorageError> {
    for tree in trees {
        for (path, version) in &tree.ancestors {
            root.require(path, version, false, u64::MAX)?;
        }
    }
    Ok(())
}
pub(super) fn claims(trees: &[StorageTree]) -> Result<BTreeMap<String, bool>, StorageError> {
    if trees.is_empty() || trees.len() > 16 {
        return Err(StorageError::Invalid);
    }
    let mut result = BTreeMap::new();
    for tree in trees {
        manifest::path(&tree.root)?;
        if trees.iter().any(|other| {
            other.root != tree.root
                && (contains(&tree.root, &other.root) || contains(&other.root, &tree.root))
        }) || result.get(&tree.root) == Some(&true)
        {
            return Err(StorageError::Invalid);
        }
        for (index, _) in tree.root.match_indices('/') {
            result.entry(tree.root[..index].into()).or_insert(false);
        }
        result.insert(tree.root.clone(), true);
    }
    Ok(result)
}
pub(crate) fn empty_directory(root: &Directory, path: &str) -> Result<(), StorageError> {
    let directory = root.read_directory(path)?;
    let entries =
        rustix::fs::Dir::read_from(&*directory.fd).map_err(|_| StorageError::Unavailable)?;
    for entry in entries {
        let entry = entry.map_err(|_| StorageError::Unavailable)?;
        if !matches!(entry.file_name().to_bytes(), b"." | b"..") {
            return Err(StorageError::Conflict);
        }
    }
    Ok(())
}
