use super::StorageError;
use std::collections::BTreeMap;
#[derive(Debug, Clone)]
pub struct ShareBinding {
    pub id: String,
    /// A named, verified committed filesystem capability, never an OS path.
    pub resource: String,
    /// Relative to that capability; an empty prefix means the capability is the share.
    pub relative_prefix: String,
}
#[derive(Debug, Clone)]
pub struct StoreBinding {
    pub code: String,
    pub uuid: String,
    pub shares: Vec<ShareBinding>,
}
#[derive(Debug, Clone)]
pub struct StoreBindings {
    stores: BTreeMap<String, StoreBinding>,
}
#[derive(Debug, Clone, Copy)]
pub struct NativeLocation<'a> {
    pub store_code: &'a str,
    pub store_uuid: &'a str,
    pub share: &'a str,
    pub dataset: &'a str,
    pub location: &'a str,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedLocation {
    pub resource: String,
    pub relative_directory: String,
}
pub(super) fn relative(value: &str, empty: bool) -> Result<(), StorageError> {
    if empty && value.is_empty() {
        return Ok(());
    }
    if value.is_empty()
        || value.len() > 4096
        || value.contains(['\0', '\\'])
        || value.split('/').count() > 64
        || value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.len() > 255)
    {
        return Err(StorageError::InvalidPath);
    }
    Ok(())
}
fn component(value: &str) -> bool {
    relative(value, false).is_ok() && !value.contains('/')
}
impl StoreBindings {
    pub fn new(stores: Vec<StoreBinding>) -> Result<Self, StorageError> {
        if stores.is_empty() || stores.len() > 256 {
            return Err(StorageError::InvalidConfiguration);
        }
        let mut result = BTreeMap::new();
        for store in stores {
            if !component(&store.code)
                || !component(&store.uuid)
                || store.shares.is_empty()
                || store.shares.len() > 256
            {
                return Err(StorageError::InvalidConfiguration);
            }
            let mut ids = std::collections::BTreeSet::new();
            for share in &store.shares {
                if !component(&share.id)
                    || share.resource.is_empty()
                    || share.resource.len() > 128
                    || share.resource.contains('\0')
                    || relative(&share.relative_prefix, true).is_err()
                    || !ids.insert(&share.id)
                {
                    return Err(StorageError::InvalidConfiguration);
                }
            }
            if result.insert(store.code.clone(), store).is_some() {
                return Err(StorageError::InvalidConfiguration);
            }
        }
        Ok(Self { stores: result })
    }
    pub fn resolve(&self, location: NativeLocation<'_>) -> Result<CommittedLocation, StorageError> {
        let store = self
            .stores
            .get(location.store_code)
            .ok_or(StorageError::Unsupported)?;
        if store.uuid != location.store_uuid {
            return Err(StorageError::IdentityMismatch);
        }
        let share = store
            .shares
            .iter()
            .find(|s| s.id == location.share)
            .ok_or(StorageError::Unsupported)?;
        relative(location.location, false)?;
        if location.location.split('/').count() < 2
            || !component(location.dataset)
            || location.location.split('/').next() != Some(location.store_uuid)
            || location.location.rsplit('/').next() != Some(location.dataset)
        {
            return Err(StorageError::IdentityMismatch);
        }
        // Use the native stored location verbatim. No hash-based path recreation,
        // default share, process directory or upstream installation root is used.
        let relative_directory = if share.relative_prefix.is_empty() {
            location.location.to_owned()
        } else {
            format!("{}/{}", share.relative_prefix, location.location)
        };
        relative(&relative_directory, false)?;
        Ok(CommittedLocation {
            resource: share.resource.clone(),
            relative_directory,
        })
    }
}
impl CommittedLocation {
    pub fn file(&self, relative_file: &str) -> Result<String, StorageError> {
        relative(relative_file, false)?;
        let path = format!("{}/{relative_file}", self.relative_directory);
        relative(&path, false)?;
        Ok(path)
    }
}
