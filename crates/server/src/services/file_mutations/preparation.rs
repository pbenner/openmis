use super::*;
use openmis_compatibility::openbis_7_0::afs::{
    Area, classify,
    operations::{Command, Place},
};
use openmis_coordination::file_extensions::SnapshotFile;
use openmis_domain::{
    entities::mutations::RecordClass,
    files::{LogicalPath, Owner},
};

pub(super) fn domain(owner: &OwnerRef) -> Result<Owner, CoordinatorError> {
    Ok(Owner {
        kind: match owner.kind.as_str() {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(CoordinatorError::Invalid),
        },
        id: owner.id.clone(),
    })
}
pub(super) fn path(path: &str) -> Result<LogicalPath, CoordinatorError> {
    LogicalPath::parse(path).map_err(|_| CoordinatorError::Precondition)
}
impl FileMutationServices {
    pub async fn new(
        deps: AfsWorkerDependencies,
        settings: AfsWorkerSettings,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
        local_time: NativeFileTime,
    ) -> Result<Self, CoordinatorError> {
        crate::services::files::worker::validate_dependencies(&deps, &settings).await?;
        Ok(Self {
            deps: Arc::new(deps),
            staging: Arc::new(tokio::sync::Semaphore::new(settings.max_concurrent_staging)),
            settings: Arc::new(settings),
            clock,
            local_time,
        })
    }
    pub fn resource(&self) -> &str {
        self.deps.storage.resource()
    }
    pub async fn prepare(
        &self,
        request: OperationRequest,
    ) -> Result<FileMutation, CoordinatorError> {
        let _slot = self
            .staging
            .try_acquire()
            .map_err(|_| CoordinatorError::Busy)?;
        tokio::time::timeout(
            self.settings.staging_deadline,
            Box::pin(self.prepare_inner(request)),
        )
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
    }
    async fn prepare_inner(
        &self,
        request: OperationRequest,
    ) -> Result<FileMutation, CoordinatorError> {
        let d = &self.deps;
        let now = (self.clock)();
        let mut selections = Vec::new();
        let (staged, effect) = match FileCommand::parse(&request)? {
            FileCommand::Annotation { source, patch } => {
                let selected = d
                    .reads
                    .resolve(&request.principal, now, &source.id)
                    .await
                    .map_err(read_error)?;
                if selected.entry.revision != source.revision {
                    return Err(CoordinatorError::Precondition);
                }
                let mut content = selected
                    .entry
                    .annotation
                    .as_ref()
                    .map(|a| a.content.clone())
                    .unwrap_or(AnnotationContent {
                        description: String::new(),
                        metadata: serde_json::json!({}),
                    });
                if let Some(value) = patch.description {
                    content.description = value;
                }
                if let Some(value) = patch.metadata {
                    content.metadata = value;
                }
                content.validate().map_err(control_error)?;
                let staged = d
                    .stager
                    .stage_metadata(
                        &request.principal,
                        now,
                        domain(&selected.entry.binding.owner)?,
                    )
                    .await?;
                selections.push(selected);
                (staged, Effect::Annotation { content })
            }
            FileCommand::Directory {
                owner,
                parent_id,
                name,
            } => {
                let parent = self
                    .parent(&request.principal, now, &owner, parent_id.as_deref())
                    .await?;
                let target = path(
                    parent
                        .as_ref()
                        .map_or("/", |s| s.entry.binding.logical_path.as_str()),
                )?
                .join(&name)
                .map_err(|_| CoordinatorError::Invalid)?;
                let owner_domain = domain(&owner)?;
                let staged = d
                    .stager
                    .stage(
                        &request.principal,
                        now,
                        BTreeMap::from([(owner.id.clone(), owner_domain)]),
                        Command::CreateDirectory {
                            target: Place {
                                owner: owner.id.clone(),
                                path: target.clone(),
                            },
                        },
                        |at| (self.local_time)(at),
                        None,
                    )
                    .await?;
                let id = d
                    .control
                    .allocate_file_identity()
                    .await
                    .map_err(control_error)?;
                let parent_binding = parent.as_ref().map(|p| p.entry.binding.clone());
                selections.extend(parent);
                (
                    staged,
                    Effect::Directory {
                        id,
                        owner,
                        path: target.as_str().into(),
                        parent: parent_binding,
                    },
                )
            }
            FileCommand::Snapshot {
                owner,
                revision,
                label,
            } => {
                let owner_domain = domain(&owner)?;
                let (view, bindings) = d
                    .reads
                    .inventory(&request.principal, now, &owner_domain, path("/")?)
                    .await
                    .map_err(read_error)?;
                if view.revision != revision {
                    return Err(CoordinatorError::Precondition);
                }
                let tree = view.tree.as_ref().ok_or(CoordinatorError::Precondition)?;
                let files: BTreeMap<_, _> = bindings
                    .into_iter()
                    .filter(|b| {
                        tree.entries()
                            .get(&format!("{}{}", tree.root(), b.logical_path))
                            .is_some_and(|v| !v.is_directory())
                    })
                    .map(|b| (b.logical_path.clone(), b))
                    .collect();
                let paths = files
                    .keys()
                    .map(|p| path(p))
                    .collect::<Result<Vec<_>, _>>()?;
                let staged = d
                    .stager
                    .stage_snapshot(&request.principal, now, owner_domain, paths, |at| {
                        (self.local_time)(at)
                    })
                    .await?;
                if staged
                    .observations
                    .get(&owner.id)
                    .is_none_or(|o| o.files_revision != revision)
                {
                    return Err(CoordinatorError::Precondition);
                }
                let entries = staged
                    .captures
                    .iter()
                    .map(|c| {
                        let binding = files
                            .get(c.logical_path.as_str())
                            .ok_or(CoordinatorError::Invalid)?;
                        Ok(SnapshotFile {
                            logical_path: c.logical_path.as_str().into(),
                            file_id: binding.id.clone(),
                            version: c.version().map_err(|_| CoordinatorError::Invalid)?,
                            size_bytes: c.size_bytes(),
                            storage_reference: c
                                .storage_reference()
                                .map_err(|_| CoordinatorError::Invalid)?,
                        })
                    })
                    .collect::<Result<Vec<_>, CoordinatorError>>()?;
                let manifest = SnapshotManifest {
                    id: d
                        .control
                        .allocate_snapshot_identity()
                        .await
                        .map_err(control_error)?,
                    owner,
                    label,
                    entries,
                };
                manifest.validate().map_err(control_error)?;
                (staged, Effect::Snapshot(manifest))
            }
            FileCommand::DeleteSnapshot(source) => {
                let snapshot = d
                    .control
                    .file_snapshot(&source.id)
                    .await
                    .map_err(control_error)?
                    .ok_or_else(|| CoordinatorError::Business("not_found".into()))?;
                let staged = d
                    .stager
                    .stage_metadata(&request.principal, now, domain(&snapshot.manifest.owner)?)
                    .await?;
                if snapshot.revision != source.revision {
                    return Err(CoordinatorError::Precondition);
                }
                (staged, Effect::DeleteSnapshot(snapshot))
            }
            command => {
                self.prepare_native(&request, command, &mut selections)
                    .await?
            }
        };
        if staged.resource != self.resource() {
            return Err(CoordinatorError::Precondition);
        }
        for selected in &selections {
            if staged
                .observations
                .get(&selected.entry.binding.owner.id)
                .is_none_or(|o| o.files_revision != selected.view.revision)
            {
                return Err(CoordinatorError::Precondition);
            }
        }
        Ok(FileMutation {
            services: self.clone(),
            request,
            staged: Some(staged),
            selections,
            effect,
            plan: None,
            authorization: None,
        })
    }
    pub(super) async fn parent(
        &self,
        actor: &str,
        now: i64,
        owner: &OwnerRef,
        id: Option<&str>,
    ) -> Result<Option<ResolvedFile>, CoordinatorError> {
        let Some(id) = id else {
            return Ok(None);
        };
        let selected = self
            .deps
            .reads
            .resolve(actor, now, id)
            .await
            .map_err(read_error)?;
        if selected.entry.binding.owner != *owner
            || selected.entry.binding.resource != self.resource()
            || !selected.entry.version.is_directory()
            || classify(&path(&selected.entry.binding.logical_path)?)
                .map_err(|_| CoordinatorError::Precondition)?
                != Area::Active
        {
            return Err(CoordinatorError::Precondition);
        }
        Ok(Some(selected))
    }
}
