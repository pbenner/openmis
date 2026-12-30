use openmis_compatibility::openbis_7_0::{
    afs::{AfsOwnerObservation, AfsOwnerReader},
    records::ReadBarrier,
    storage::StorageError,
};
use openmis_coordination::{
    file_extensions::OwnerRef,
    publication::{NativeCommittedFiles, Publication},
    storage_participant::StorageTree,
};
use openmis_domain::{entities::mutations::RecordClass, files::Owner};
use sha2::{Digest, Sha256};
use std::time::Duration;
mod browse;
mod downloads;
mod entries;
mod inventory;
mod snapshot_downloads;
pub use browse::{AfsBrowse, BrowseCursor, ObservedPage};
pub use downloads::OpenedFile;
pub use entries::{ResolvedEntry, ResolvedFile};

enum Selection {
    Observe,
    Entry(openmis_coordination::file_identities::FileBinding),
    Download(
        openmis_coordination::file_identities::FileBinding,
        Option<String>,
    ),
    Snapshot(
        openmis_coordination::file_extensions::CapturedVersion,
        Option<OwnerRef>,
    ),
    Browse(AfsBrowse),
    Inventory(openmis_domain::files::LogicalPath),
    LogicalEntry(openmis_domain::files::LogicalPath),
}
struct ReadResult {
    view: ObservedFiles,
    entry: Option<ResolvedEntry>,
    page: Option<ObservedPage>,
    parent: Option<openmis_coordination::file_identities::FileBinding>,
    download: Option<OpenedFile>,
    bindings: Vec<openmis_coordination::file_identities::FileBinding>,
}

#[derive(Clone, Copy)]
pub struct AfsReadSettings {
    pub max_entries: usize,
    pub max_bytes: usize,
    pub deadline: Duration,
}
pub struct AfsReadServices {
    control: openmis_coordination::control::ControlStore,
    catalog: AfsOwnerReader,
    publication: Publication,
    files: NativeCommittedFiles,
    settings: AfsReadSettings,
}
/// Internal service result, intentionally not serializable: paths, native
/// versions and catalog locations must never become public response fields.
pub struct ObservedFiles {
    pub owner: AfsOwnerObservation,
    pub tree: Option<StorageTree>,
    pub revision: String,
}
/// Authorized catalog view independent of storage availability. This cannot
/// certify a file version or authorize publication of bytes.
pub struct OwnerView {
    pub owner: AfsOwnerObservation,
    pub revision: String,
}
impl AfsReadServices {
    pub fn new(
        control: openmis_coordination::control::ControlStore,
        catalog: AfsOwnerReader,
        publication: Publication,
        files: NativeCommittedFiles,
        settings: AfsReadSettings,
    ) -> Result<Self, StorageError> {
        if !(1..=16_384).contains(&settings.max_entries)
            || !(1024..=8_388_608).contains(&settings.max_bytes)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            control,
            catalog,
            publication,
            files,
            settings,
        })
    }
    pub async fn observe(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
    ) -> Result<ObservedFiles, StorageError> {
        self.read(actor, now, owner, Selection::Observe, true)
            .await
            .map(|result| result.view)
    }
    pub async fn owner_view(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
    ) -> Result<OwnerView, StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            let before = self
                .catalog
                .observe(actor, now, owner)
                .await?
                .ok_or(StorageError::NotFound)?;
            let kind = match owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(StorageError::Unsupported),
            };
            let mut scopes = before.publication_scopes.clone();
            scopes.push(
                OwnerRef {
                    kind: kind.into(),
                    id: owner.id.clone(),
                }
                .scope(),
            );
            let permit = self.publication.enter(scopes).await?;
            let after = self
                .catalog
                .observe(actor, now, owner)
                .await?
                .ok_or(StorageError::NotFound)?;
            if before != after {
                return Err(StorageError::Unavailable);
            }
            let revision = format!(
                "{:x}",
                Sha256::digest(
                    serde_json::to_vec(&(&after.revision, self.publication.revision(&permit)))
                        .map_err(|_| StorageError::Unavailable)?
                )
            );
            self.publication.finish(permit).await?;
            Ok(OwnerView {
                owner: after,
                revision,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    async fn read(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        selection: Selection,
        hash: bool,
    ) -> Result<ReadResult, StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            let before = self
                .catalog
                .observe(actor, now, owner)
                .await?
                .ok_or(StorageError::NotFound)?;
            let kind = match owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(StorageError::Unsupported),
            };
            let mut scopes = before.publication_scopes.clone();
            scopes.push(
                OwnerRef {
                    kind: kind.into(),
                    id: owner.id.clone(),
                }
                .scope(),
            );
            let permit = self.publication.enter(scopes).await?;
            let tree = if let Some(location) = &before.location {
                let tree = self.tree(&permit, location, hash).await?;
                // A registered owner with missing bytes is unavailable, never
                // an apparently empty owner that could overwrite lost data.
                if tree
                    .entries()
                    .get(tree.root())
                    .is_none_or(|v| !v.is_directory())
                {
                    return Err(StorageError::Unavailable);
                }
                Some(tree)
            } else {
                None
            };
            let after = self
                .catalog
                .observe(actor, now, owner)
                .await?
                .ok_or(StorageError::NotFound)?;
            if before != after {
                return Err(StorageError::Unavailable);
            }
            if let Some(location) = &after.location
                && tree.as_ref() != Some(&self.tree(&permit, location, hash).await?)
            {
                return Err(StorageError::Unavailable);
            }
            let bytes = serde_json::to_vec(&(
                &after.revision,
                tree.as_ref().map(StorageTree::metadata),
                self.publication.revision(&permit),
            ))
            .map_err(|_| StorageError::Unavailable)?;
            let revision = format!("{:x}", Sha256::digest(bytes));
            let view = ObservedFiles {
                owner: after,
                tree,
                revision,
            };
            let mut download = None;
            let mut bindings = Vec::new();
            let (entry, page) = match selection {
                Selection::Observe => (None, None),
                Selection::Entry(binding) => {
                    (Some(self.resolve_in(&permit, &view, binding).await?), None)
                }
                Selection::Download(binding, expected_version) => {
                    let entry = self.resolve_in(&permit, &view, binding).await?;
                    let version = entry.content_version(&view)?;
                    if entry.version.is_directory() {
                        return Err(StorageError::NotFound);
                    }
                    if expected_version
                        .as_ref()
                        .is_some_and(|expected| expected != &version)
                    {
                        return Err(StorageError::Unavailable);
                    }
                    let location = view
                        .owner
                        .location
                        .as_ref()
                        .ok_or(StorageError::Unavailable)?;
                    let path =
                        openmis_domain::files::LogicalPath::parse(&entry.binding.logical_path)
                            .map_err(|_| StorageError::Unavailable)?;
                    let pinned = self
                        .files
                        .pin_version(
                            &permit,
                            location,
                            &path,
                            entry.version.clone(),
                            Some(&entry.binding.object_key),
                        )
                        .await?;
                    download = Some(OpenedFile {
                        pinned,
                        access: downloads::StreamAccess {
                            file_id: entry.binding.id.clone(),
                            owner: entry.binding.owner.clone(),
                            current_owner: Some(entry.binding.owner.clone()),
                        },
                        version,
                    });
                    (Some(entry), None)
                }
                Selection::Snapshot(captured, current_owner) => {
                    download = Some(
                        self.pin_snapshot(&permit, &view, captured, current_owner)
                            .await?,
                    );
                    (None, None)
                }
                Selection::Browse(browse) => {
                    (None, Some(self.browse_in(&permit, &view, browse).await?))
                }
                Selection::Inventory(root) => {
                    bindings = self.inventory_in(&permit, &view, &root).await?;
                    (None, None)
                }
                Selection::LogicalEntry(path) => {
                    let binding = self.logical_binding(&permit, &view, &path).await?;
                    (Some(self.resolve_in(&permit, &view, binding).await?), None)
                }
            };
            let parent = if let Some(entry) = &entry {
                self.parent_in(&permit, &view, entry).await?
            } else {
                None
            };
            if download.is_some() {
                let current = self
                    .catalog
                    .observe(actor, now, owner)
                    .await?
                    .ok_or(StorageError::NotFound)?;
                if current != view.owner {
                    return Err(StorageError::Unavailable);
                }
            }
            self.publication.finish(permit).await?;
            Ok(ReadResult {
                view,
                entry,
                page,
                parent,
                download,
                bindings,
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    async fn tree(
        &self,
        permit: &openmis_coordination::publication::RecordPermit,
        location: &openmis_compatibility::openbis_7_0::storage::CommittedLocation,
        hash: bool,
    ) -> Result<StorageTree, StorageError> {
        if hash {
            self.files
                .tree(
                    permit,
                    location,
                    self.settings.max_entries,
                    self.settings.max_bytes,
                )
                .await
        } else {
            self.files
                .tree_metadata(
                    permit,
                    location,
                    self.settings.max_entries,
                    self.settings.max_bytes,
                )
                .await
        }
    }
}
