//! Physical configuration roots and logical untrusted names have distinct validation.
//! Resolution does not open a file; storage adapters must use race-safe anchored I/O.
use super::{Config, ConfigError};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn error(key: &str, code: &'static str) -> ConfigError {
    ConfigError::new(key, "resolved_path", code)
}
fn directory(path: &Path, key: &str) -> Result<PathBuf, ConfigError> {
    let actual = path
        .canonicalize()
        .map_err(|_| error(key, "directory_missing_or_unreadable"))?;
    if !actual.is_dir() {
        return Err(error(key, "expected_directory"));
    }
    fs::read_dir(&actual).map_err(|_| error(key, "directory_unreadable"))?;
    Ok(actual)
}
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub(super) fn validate_roots(config: &mut Config, file: Option<&Path>) -> Result<(), ConfigError> {
    let manifest = config
        .installation
        .manifest
        .canonicalize()
        .map_err(|_| error("installation.manifest", "manifest_missing"))?;
    if !manifest.is_file() || fs::File::open(&manifest).is_err() {
        return Err(error("installation.manifest", "manifest_unreadable"));
    }
    config.installation.manifest = manifest;
    if let Some(path) = &mut config.auth.providers_file {
        *path = path
            .canonicalize()
            .map_err(|_| error("auth.providers_file", "authentication_file_missing"))?;
    }
    config.storage.committed_root =
        directory(&config.storage.committed_root, "storage.committed_root")?;
    let mut owned = Vec::new();
    for (key, path) in [
        ("storage.state_root", &mut config.storage.state_root),
        ("storage.staging_root", &mut config.storage.staging_root),
        ("storage.cache_root", &mut config.storage.cache_root),
        ("storage.temporary_root", &mut config.storage.temporary_root),
    ] {
        *path = directory(path, key)?;
        owned.push((key, path.clone()));
    }
    if let Some(root) = &mut config.storage.log_root {
        *root = directory(root, "storage.log_root")?;
        owned.push(("storage.log_root", root.clone()));
    }
    if let Some(root) = &mut config.resources.static_assets_root {
        *root = directory(root, "resources.static_assets_root")?;
    }
    if let Some(root) = &mut config.resources.catalog_root {
        *root = directory(root, "resources.catalog_root")?;
        if overlaps(root, &config.storage.committed_root) {
            return Err(error("resources.catalog_root", "unsafe_root_overlap"));
        }
    }
    for (index, (key, path)) in owned.iter().enumerate() {
        if overlaps(path, &config.storage.committed_root)
            || config.installation.manifest.starts_with(path)
            || file.is_some_and(|p| p.starts_with(path))
            || config
                .auth
                .providers_file
                .as_ref()
                .is_some_and(|p| p.starts_with(path))
            || config
                .resources
                .static_assets_root
                .as_ref()
                .is_some_and(|p| overlaps(path, p))
            || config
                .resources
                .catalog_root
                .as_ref()
                .is_some_and(|p| overlaps(path, p))
            || owned
                .iter()
                .skip(index + 1)
                .any(|(_, other)| overlaps(path, other))
        {
            return Err(error(key, "unsafe_root_overlap"));
        }
        let metadata = fs::metadata(path).map_err(|_| error(key, "directory_unreadable"))?;
        if metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.permissions().mode() & 0o002 != 0
        {
            return Err(error(key, "unsafe_owned_directory_owner_or_permissions"));
        }
    }
    // All values/roots/overlaps are validated first. Only explicitly owned directories
    // receive a temporary permission probe; native research directories are never written.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for (key, root) in owned {
        let probe = root.join(format!(
            ".openmis-access-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&probe)
            .map_err(|_| error(key, "owned_directory_unwritable"))?;
        drop(file);
        fs::remove_file(probe).map_err(|_| error(key, "owned_directory_cleanup_failed"))?;
    }
    Ok(())
}

pub fn resolve_logical(root: &Path, name: &str) -> Result<PathBuf, ConfigError> {
    let input = Path::new(name);
    if !root.is_absolute()
        || name.is_empty()
        || name.contains('\\')
        || name.contains('\0')
        || input.is_absolute()
        || input
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(error("logical_path", "invalid_relative_name"));
    }
    let root = root
        .canonicalize()
        .map_err(|_| error("logical_root", "directory_missing"))?;
    if !root.is_dir() {
        return Err(error("logical_root", "expected_directory"));
    }
    let mut result = root.clone();
    for component in input.components() {
        result.push(component.as_os_str());
        match fs::symlink_metadata(&result) {
            Ok(_) => {
                let actual = result
                    .canonicalize()
                    .map_err(|_| error("logical_path", "unresolvable_link"))?;
                if !actual.starts_with(&root) {
                    return Err(error("logical_path", "escaping_link"));
                }
                result = actual;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(error("logical_path", "inaccessible_component")),
        }
    }
    Ok(result)
}

/// Check every existing component without creating files during inspection.
pub(crate) fn standalone_root(path: &Path, key: &str) -> Result<PathBuf, ConfigError> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err(error(key, "invalid_root"));
    }
    let mut p = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) {
            return Err(error(key, "invalid_root"));
        }
        p.push(part);
        match fs::symlink_metadata(&p) {
            Ok(m) if !m.is_dir() => return Err(error(key, "unsafe_path_component")),
            Ok(m)
                if p == path
                    && (m.uid() != rustix::process::geteuid().as_raw()
                        || m.mode() & 0o022 != 0) =>
            {
                return Err(error(key, "unsafe_owned_directory_owner_or_permissions"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(error(key, "directory_unreadable")),
        }
    }
    Ok(p)
}
