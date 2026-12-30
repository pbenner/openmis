//! Bounded identity inventory for recursive worker operations, under one permit.
use super::*;
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use openmis_coordination::{
    file_identities::{FileBinding, FileObservation},
    publication::RecordPermit,
};
use openmis_domain::files::LogicalPath;
impl AfsReadServices {
    /// Trusted logical lookup for worker-selected parents. Public routes use IDs.
    pub async fn resolve_path(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        path: LogicalPath,
    ) -> Result<ResolvedFile, StorageError> {
        let result = self
            .read(actor, now, owner, Selection::LogicalEntry(path), true)
            .await?;
        Ok(ResolvedFile {
            view: result.view,
            entry: result.entry.ok_or(StorageError::Unavailable)?,
            parent: result.parent,
        })
    }
    pub(super) async fn logical_binding(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        path: &LogicalPath,
    ) -> Result<FileBinding, StorageError> {
        if path.is_root()
            || !matches!(
                classify(path).map_err(|_| StorageError::InvalidPath)?,
                Area::Active | Area::Trash
            )
        {
            return Err(StorageError::NotFound);
        }
        let tree = view.tree.as_ref().ok_or(StorageError::NotFound)?;
        let location = view.owner.location.as_ref().ok_or(StorageError::NotFound)?;
        if !tree
            .entries()
            .contains_key(&format!("{}{}", tree.root(), path.as_str()))
        {
            return Err(StorageError::NotFound);
        }
        let owner = OwnerRef {
            kind: match view.owner.owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(StorageError::Unsupported),
            }
            .into(),
            id: view.owner.owner.id.clone(),
        };
        let object = self
            .files
            .object_identity(permit, location, tree, path)
            .await?;
        self.publication
            .observe_file_identities(
                permit,
                vec![FileObservation {
                    owner,
                    resource: location.resource.clone(),
                    logical_path: path.as_str().into(),
                    object,
                }],
            )
            .await
            .map_err(|_| StorageError::Unavailable)?
            .pop()
            .ok_or(StorageError::Unavailable)
    }
    pub async fn inventory(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        root: LogicalPath,
    ) -> Result<(ObservedFiles, Vec<FileBinding>), StorageError> {
        let result = self
            .read(actor, now, owner, Selection::Inventory(root), true)
            .await?;
        Ok((result.view, result.bindings))
    }
    pub(super) async fn inventory_in(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        root: &LogicalPath,
    ) -> Result<Vec<FileBinding>, StorageError> {
        let area = classify(root).map_err(|_| StorageError::InvalidPath)?;
        if !matches!(area, Area::Active | Area::Trash) {
            return Err(StorageError::InvalidPath);
        }
        let Some(tree) = &view.tree else {
            return Ok(Vec::new());
        };
        let location = view
            .owner
            .location
            .as_ref()
            .ok_or(StorageError::Unavailable)?;
        let owner = OwnerRef {
            kind: match view.owner.owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(StorageError::Unsupported),
            }
            .into(),
            id: view.owner.owner.id.clone(),
        };
        let mut observations = Vec::new();
        for physical in tree.entries().keys() {
            let relative = physical
                .strip_prefix(tree.root())
                .ok_or(StorageError::Unavailable)?;
            if relative.is_empty() {
                continue;
            }
            let path = LogicalPath::parse(relative).map_err(|_| StorageError::Unavailable)?;
            if !root.contains(&path)
                || classify(&path).map_err(|_| StorageError::Unavailable)? != area
            {
                continue;
            }
            if observations.len() == 256 {
                return Err(StorageError::Capacity);
            }
            observations.push(FileObservation {
                owner: owner.clone(),
                resource: location.resource.clone(),
                logical_path: path.as_str().into(),
                object: self
                    .files
                    .object_identity(permit, location, tree, &path)
                    .await?,
            });
        }
        if observations.is_empty() {
            return Ok(Vec::new());
        }
        self.publication
            .observe_file_identities(permit, observations)
            .await
            .map_err(|_| StorageError::Unavailable)
    }
}
