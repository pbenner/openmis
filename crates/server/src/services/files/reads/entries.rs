use super::*;
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use openmis_coordination::{
    file_extensions::FileAnnotation, file_identities::FileBinding, publication::RecordPermit,
    storage_participant::StorageVersion,
};
use openmis_domain::files::LogicalPath;

/// Internal checked facts. The binding is a locator, not a public representation;
/// its native path and filesystem key must not be sent to a client.
pub struct ResolvedEntry {
    pub binding: FileBinding,
    pub version: StorageVersion,
    pub annotation: Option<FileAnnotation>,
    pub revision: String,
}
pub struct ResolvedFile {
    pub view: ObservedFiles,
    pub entry: ResolvedEntry,
    pub parent: Option<FileBinding>,
}
impl ResolvedEntry {
    /// Opaque native content token, independent of OpenMIS annotations. This is
    /// a metadata observation, not a byte checksum or a publication after-image.
    pub fn content_version(&self, view: &ObservedFiles) -> Result<String, StorageError> {
        let tree = view.tree.as_ref().ok_or(StorageError::Unavailable)?;
        self.content_version_in(tree)
    }
    pub fn content_version_in(&self, tree: &StorageTree) -> Result<String, StorageError> {
        let path = format!("{}{}", tree.root(), self.binding.logical_path);
        if self.version.is_directory() {
            let prefix = format!("{path}/");
            let native: Vec<_> = tree
                .entries()
                .iter()
                .filter(|(p, _)| **p == path || p.starts_with(&prefix))
                .map(|(p, v)| (p.strip_prefix(&path).unwrap_or(p), v.metadata()))
                .collect();
            return Ok(format!(
                "{:x}",
                Sha256::digest(
                    serde_json::to_vec(&("openmis.directory-content-version/1", native))
                        .map_err(|_| StorageError::Unavailable)?
                )
            ));
        }
        let modified = tree.modified_unix_millis(&path);
        Ok(format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&(
                    "openmis.file-content-version/1",
                    self.version.metadata(),
                    modified
                ))
                .map_err(|_| StorageError::Unavailable)?
            )
        ))
    }
}
pub(super) fn control_error(
    error: openmis_coordination::management::ManagementError,
) -> StorageError {
    use openmis_coordination::management::ManagementError;
    match error {
        ManagementError::NotFound | ManagementError::Precondition => StorageError::NotFound,
        ManagementError::Capacity => StorageError::Capacity,
        _ => StorageError::Unavailable,
    }
}
impl AfsReadServices {
    pub async fn resolve(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<ResolvedFile, StorageError> {
        self.resolve_mode(actor, now, id, true).await
    }
    pub async fn describe(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<ResolvedFile, StorageError> {
        self.resolve_mode(actor, now, id, false).await
    }
    async fn resolve_mode(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        hash: bool,
    ) -> Result<ResolvedFile, StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            let binding = self
                .control
                .file_binding(id)
                .await
                .map_err(control_error)?
                .ok_or(StorageError::NotFound)?;
            let owner = Owner {
                kind: match binding.owner.kind.as_str() {
                    "objects" => RecordClass::Object,
                    "collections" => RecordClass::Collection,
                    _ => return Err(StorageError::NotFound),
                },
                id: binding.owner.id.clone(),
            };
            let result = self
                .read(actor, now, &owner, Selection::Entry(binding), hash)
                .await?;
            Ok(ResolvedFile {
                view: result.view,
                entry: result.entry.ok_or(StorageError::Unavailable)?,
                parent: result.parent,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub(super) async fn parent_in(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        entry: &ResolvedEntry,
    ) -> Result<Option<FileBinding>, StorageError> {
        let parent = LogicalPath::parse(&entry.binding.logical_path)
            .map_err(|_| StorageError::Unavailable)?
            .parent();
        let Some(parent) = parent else {
            return Ok(None);
        };
        if parent.is_root()
            || classify(&parent).map_err(|_| StorageError::Unavailable)? == Area::Reserved
        {
            return Ok(None);
        }
        let location = view
            .owner
            .location
            .as_ref()
            .ok_or(StorageError::Unavailable)?;
        let tree = view.tree.as_ref().ok_or(StorageError::Unavailable)?;
        let physical = format!("{}{}", tree.root(), parent.as_str());
        if tree
            .entries()
            .get(&physical)
            .is_none_or(|v| !v.is_directory())
        {
            return Err(StorageError::Unavailable);
        }
        let observation = openmis_coordination::file_identities::FileObservation {
            owner: entry.binding.owner.clone(),
            resource: location.resource.clone(),
            logical_path: parent.as_str().into(),
            object: self
                .files
                .object_identity(permit, location, tree, &parent)
                .await?,
        };
        let mut bindings = self
            .publication
            .observe_file_identities(permit, vec![observation])
            .await
            .map_err(|_| StorageError::Unavailable)?;
        bindings.pop().map(Some).ok_or(StorageError::Unavailable)
    }
    pub(super) async fn resolve_in(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        binding: FileBinding,
    ) -> Result<ResolvedEntry, StorageError> {
        if self
            .control
            .file_binding(&binding.id)
            .await
            .map_err(control_error)?
            .as_ref()
            != Some(&binding)
        {
            return Err(StorageError::Unavailable);
        }
        let path = LogicalPath::parse(&binding.logical_path).map_err(|_| StorageError::NotFound)?;
        if !matches!(
            classify(&path).map_err(|_| StorageError::NotFound)?,
            Area::Active | Area::Trash
        ) {
            return Err(StorageError::NotFound);
        }
        let location = view.owner.location.as_ref().ok_or(StorageError::NotFound)?;
        let tree = view.tree.as_ref().ok_or(StorageError::Unavailable)?;
        if binding.resource != location.resource {
            return Err(StorageError::NotFound);
        }
        let object = self
            .files
            .object_identity(permit, location, tree, &path)
            .await?;
        if object.key() != binding.object_key {
            return Err(StorageError::NotFound);
        }
        let physical = if path.is_root() {
            tree.root().to_owned()
        } else {
            format!("{}{}", tree.root(), path.as_str())
        };
        let version = tree
            .entries()
            .get(&physical)
            .ok_or(StorageError::NotFound)?
            .clone();
        let annotation = self
            .control
            .file_annotation(&binding.owner, &binding.id)
            .await
            .map_err(control_error)?;
        let revision = super::super::file_revision(
            &binding,
            tree,
            annotation.as_ref().map(|a| a.revision.as_str()),
        )?;
        Ok(ResolvedEntry {
            binding,
            version,
            annotation,
            revision,
        })
    }
}
