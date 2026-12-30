//! File preconditions cover the selected object and, for directories, its full
//! subtree. Authorization/publication freshness is checked separately by readers.
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_coordination::{file_identities::FileBinding, storage_participant::StorageTree};
use sha2::{Digest, Sha256};

pub fn file_revision(
    binding: &FileBinding,
    tree: &StorageTree,
    annotation: Option<&str>,
) -> Result<String, StorageError> {
    let physical = if binding.logical_path == "/" {
        tree.root().to_owned()
    } else {
        format!("{}{}", tree.root(), binding.logical_path)
    };
    let selected = tree
        .entries()
        .get(&physical)
        .ok_or(StorageError::NotFound)?;
    let descendants = format!("{physical}/");
    let native: Vec<_> = tree
        .entries()
        .iter()
        .filter(|(path, _)| {
            **path == physical || (selected.is_directory() && path.starts_with(&descendants))
        })
        .map(|(path, version)| {
            (
                path.strip_prefix(tree.root()).unwrap_or(path),
                version.metadata(),
                if version.is_directory() {
                    None
                } else {
                    tree.modified_unix_millis(path)
                },
            )
        })
        .collect();
    let document = serde_json::to_vec(&(
        "openmis.entity-file-revision/3",
        binding,
        native,
        annotation,
    ))
    .map_err(|_| StorageError::Unavailable)?;
    Ok(format!("{:x}", Sha256::digest(document)))
}
