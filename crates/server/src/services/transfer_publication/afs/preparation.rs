use super::*;
use openmis_compatibility::openbis_7_0::afs::{
    Area, classify,
    operations::{Command, Place},
};
use openmis_contracts::{Wire, dto, values::Nullable};
use openmis_coordination::{file_extensions::OwnerRef, transfers::PublishedKind};
use openmis_domain::{
    entities::mutations::RecordClass,
    files::{LogicalPath, Owner},
};

impl AfsTransferServices {
    pub async fn new(
        deps: AfsTransferDependencies,
        settings: AfsTransferSettings,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Result<Self, CoordinatorError> {
        crate::services::files::worker::validate_dependencies(&deps, &settings).await?;
        Ok(Self {
            deps: Arc::new(deps),
            staging: Arc::new(tokio::sync::Semaphore::new(settings.max_concurrent_staging)),
            settings: Arc::new(settings),
            clock,
        })
    }
    pub async fn prepare(
        &self,
        request: OperationRequest,
        upload: VerifiedUpload,
    ) -> Result<AfsTransferMutation, CoordinatorError> {
        let _slot = self
            .staging
            .try_acquire()
            .map_err(|_| CoordinatorError::Busy)?;
        tokio::time::timeout(
            self.settings.staging_deadline,
            // Keep the large composed staging future off callers' stacks.
            Box::pin(self.prepare_inner(request, upload)),
        )
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
    }
    async fn prepare_inner(
        &self,
        request: OperationRequest,
        upload: VerifiedUpload,
    ) -> Result<AfsTransferMutation, CoordinatorError> {
        let d = &self.deps;
        let now = (self.clock)();
        let (transfer, mut inputs) =
            super::super::verified::inputs(&d.control, d.storage.resource(), &request, upload, now)
                .await?;
        if transfer.manifest.files().len() > 256 {
            return Err(CoordinatorError::Busy);
        }
        let owner = Owner {
            kind: match transfer.owner.kind.as_str() {
                "objects" => RecordClass::Object,
                "collections" => RecordClass::Collection,
                _ => return Err(CoordinatorError::Invalid),
            },
            id: transfer.owner.id.clone(),
        };
        let owner_ref = OwnerRef {
            kind: transfer.owner.kind.clone(),
            id: owner.id.clone(),
        };
        let target = dto::TransferTarget::from_json(&transfer.identity["target"].to_string())
            .map_err(|_| CoordinatorError::Invalid)?;
        let (selection, parent, replacement) = match target {
            dto::TransferTarget::EntityFiles {
                owner: requested,
                parent_id,
            } => {
                let kind = match requested.kind {
                    dto::EntityKind::Objects => "objects",
                    dto::EntityKind::Collections => "collections",
                    _ => return Err(CoordinatorError::Invalid),
                };
                if requested.id.0 != owner.id || kind != owner_ref.kind {
                    return Err(CoordinatorError::Precondition);
                }
                match parent_id {
                    Nullable::Null => (
                        None,
                        LogicalPath::parse("/").map_err(|_| CoordinatorError::Invalid)?,
                        false,
                    ),
                    Nullable::Value(id) => {
                        let selected = d
                            .reads
                            .resolve(&request.principal, now, &id.0)
                            .await
                            .map_err(read_error)?;
                        check_selection(&selected, &owner_ref, d.storage.resource(), true)?;
                        let parent = LogicalPath::parse(&selected.entry.binding.logical_path)
                            .map_err(|_| CoordinatorError::Precondition)?;
                        (Some(selected), parent, false)
                    }
                }
            }
            dto::TransferTarget::EntityFileReplacement {
                file_id,
                expected_revision,
            } => {
                if transfer.manifest.files().len() != 1 {
                    return Err(CoordinatorError::Invalid);
                }
                let selected = d
                    .reads
                    .resolve(&request.principal, now, &file_id.0)
                    .await
                    .map_err(read_error)?;
                check_selection(&selected, &owner_ref, d.storage.resource(), false)?;
                if selected.entry.revision != expected_revision.0 {
                    return Err(CoordinatorError::Precondition);
                }
                let path = LogicalPath::parse(&selected.entry.binding.logical_path)
                    .map_err(|_| CoordinatorError::Precondition)?;
                (Some(selected), path, true)
            }
            _ => return Err(CoordinatorError::Invalid),
        };
        let mut files = BTreeMap::new();
        let mut changes = Vec::new();
        let mut resources = Vec::new();
        for file in transfer.manifest.files() {
            let path = if replacement {
                parent.clone()
            } else {
                LogicalPath::parse(&format!(
                    "{}/{}",
                    parent.as_str().trim_end_matches('/'),
                    file.logical_path
                ))
                .map_err(|_| CoordinatorError::Invalid)?
            };
            let content = inputs
                .remove(&file.file_key)
                .ok_or(CoordinatorError::Invalid)?
                .into_staged();
            let object = d.storage.staged_identity(&content).await?;
            let before = if replacement {
                Some(
                    selection
                        .as_ref()
                        .ok_or(CoordinatorError::Invalid)?
                        .entry
                        .binding
                        .clone(),
                )
            } else {
                None
            };
            let id = if let Some(before) = &before {
                before.id.clone()
            } else {
                d.control
                    .allocate_file_identity()
                    .await
                    .map_err(control_error)?
            };
            resources.push(PublishedResource {
                kind: PublishedKind::EntityFile,
                id: id.clone(),
            });
            changes.push(BindingChange {
                before,
                after: Some(FileBinding {
                    id,
                    owner: owner_ref.clone(),
                    resource: d.storage.resource().into(),
                    logical_path: path.as_str().into(),
                    object_key: object.key(),
                }),
            });
            if files.insert(path, content).is_some() {
                return Err(CoordinatorError::Invalid);
            }
        }
        let staged = if replacement {
            d.stager
                .stage(
                    &request.principal,
                    now,
                    BTreeMap::from([(owner.id.clone(), owner.clone())]),
                    Command::Replace {
                        source: Place {
                            owner: owner.id.clone(),
                            path: parent,
                        },
                    },
                    |_| Err(openmis_domain::files::Error::Unsupported),
                    files.into_values().next(),
                )
                .await?
        } else {
            d.stager
                .stage_uploads(&request.principal, now, owner.clone(), files, |_| {
                    Err(openmis_domain::files::Error::Unsupported)
                })
                .await?
        };
        if staged.resource != transfer.resource
            || staged.owners.len() != 1
            || staged.owners[0].owner != owner
        {
            return Err(CoordinatorError::Precondition);
        }
        if let Some(selected) = &selection
            && staged
                .observations
                .get(&owner.id)
                .is_none_or(|o| o.files_revision != selected.view.revision)
        {
            return Err(CoordinatorError::Precondition);
        }
        let root = &staged.owners[0].location.relative_directory;
        let paths = changes
            .iter()
            .map(|change| {
                let after = change.after.as_ref().ok_or(CoordinatorError::Invalid)?;
                Ok(PublicationPath {
                    path: format!("{root}{}", after.logical_path),
                    file_id: after.id.clone(),
                    before: change.before.as_ref().map(|b| b.object_key.clone()),
                    after: after.object_key.clone(),
                })
            })
            .collect::<Result<Vec<_>, CoordinatorError>>()?;
        Ok(AfsTransferMutation {
            services: self.clone(),
            request,
            transfer,
            staged: Some(staged),
            selection,
            changes,
            paths,
            resources,
            plan: None,
            authorization: None,
        })
    }
}
fn check_selection(
    selected: &ResolvedFile,
    owner: &OwnerRef,
    resource: &str,
    directory: bool,
) -> Result<(), CoordinatorError> {
    let path = LogicalPath::parse(&selected.entry.binding.logical_path)
        .map_err(|_| CoordinatorError::Precondition)?;
    if selected.entry.binding.owner != *owner
        || selected.entry.binding.resource != resource
        || selected.entry.version.is_directory() != directory
        || classify(&path).map_err(|_| CoordinatorError::Precondition)? != Area::Active
    {
        return Err(CoordinatorError::Precondition);
    }
    Ok(())
}
