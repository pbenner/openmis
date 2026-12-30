//! Select logical sources/destinations and reserve new public IDs before native
//! admission. The admitted projection supplies actual after-image object keys.
use super::preparation::{domain, path};
use super::*;
use crate::services::file_commands::RestoreParent;
use openmis_compatibility::openbis_7_0::{
    afs::{
        Area, classify,
        operations::{Command, Place},
    },
    storage::StorageError,
};
use openmis_coordination::storage_participant::StorageChange;

impl FileMutationServices {
    pub(super) async fn prepare_native(
        &self,
        request: &OperationRequest,
        command: FileCommand,
        selections: &mut Vec<ResolvedFile>,
    ) -> Result<(StagedAfsCommand, Effect), CoordinatorError> {
        let d = &self.deps;
        let now = (self.clock)();
        let source = match &command {
            FileCommand::Move { source, .. }
            | FileCommand::Copy { source, .. }
            | FileCommand::Restore { source, .. }
            | FileCommand::Trash(source)
            | FileCommand::Purge(source) => source,
            _ => return Err(CoordinatorError::Invalid),
        };
        let selected = d
            .reads
            .resolve(&request.principal, now, &source.id)
            .await
            .map_err(read_error)?;
        if selected.entry.revision != source.revision
            || selected.entry.binding.resource != self.resource()
        {
            return Err(CoordinatorError::Precondition);
        }
        let source_path = path(&selected.entry.binding.logical_path)?;
        let source_owner = selected.entry.binding.owner.clone();
        let source_place = Place {
            owner: source_owner.id.clone(),
            path: source_path.clone(),
        };
        let purge = matches!(command, FileCommand::Purge(_));
        let copy = matches!(command, FileCommand::Copy { .. });
        let trash = matches!(command, FileCommand::Trash(_));
        let mut merged = None;
        let restoring = matches!(command, FileCommand::Restore { .. });
        let area = classify(&source_path).map_err(|_| CoordinatorError::Precondition)?;
        if area
            != if purge || restoring {
                Area::Trash
            } else {
                Area::Active
            }
        {
            return Err(CoordinatorError::Conflict);
        }
        let (view, mut before) = d
            .reads
            .inventory(
                &request.principal,
                now,
                &domain(&source_owner)?,
                source_path.clone(),
            )
            .await
            .map_err(read_error)?;
        if view.revision != selected.view.revision || before.is_empty() {
            return Err(CoordinatorError::Precondition);
        }
        let mut parent = None;
        let (destination_owner, target_path) = match &command {
            FileCommand::Move { destination, .. } | FileCommand::Copy { destination, .. } => {
                parent = self
                    .parent(
                        &request.principal,
                        now,
                        &destination.owner,
                        destination.parent_id.as_deref(),
                    )
                    .await?;
                let base = path(
                    parent
                        .as_ref()
                        .map_or("/", |p| p.entry.binding.logical_path.as_str()),
                )?;
                let name = destination
                    .name
                    .as_deref()
                    .or(source_path.name())
                    .ok_or(CoordinatorError::Invalid)?;
                (
                    destination.owner.clone(),
                    base.join(name).map_err(|_| CoordinatorError::Invalid)?,
                )
            }
            FileCommand::Restore {
                parent: requested,
                name,
                ..
            } => {
                let original = openmis_compatibility::openbis_7_0::afs::restore_path(&source_path)
                    .map_err(|_| CoordinatorError::Conflict)?;
                let base = match requested {
                    RestoreParent::Original => {
                        original.parent().ok_or(CoordinatorError::Precondition)?
                    }
                    RestoreParent::Root => path("/")?,
                    RestoreParent::Directory(id) => {
                        parent = self
                            .parent(&request.principal, now, &source_owner, Some(id))
                            .await?;
                        path(
                            &parent
                                .as_ref()
                                .ok_or(CoordinatorError::Precondition)?
                                .entry
                                .binding
                                .logical_path,
                        )?
                    }
                };
                (
                    source_owner.clone(),
                    base.join(
                        name.as_deref()
                            .or(original.name())
                            .ok_or(CoordinatorError::Invalid)?,
                    )
                    .map_err(|_| CoordinatorError::Invalid)?,
                )
            }
            FileCommand::Trash(_) => (
                source_owner.clone(),
                openmis_compatibility::openbis_7_0::afs::trash_path(&source_path)
                    .map_err(|_| CoordinatorError::Invalid)?,
            ),
            FileCommand::Purge(_) => (source_owner.clone(), source_path.clone()),
            _ => return Err(CoordinatorError::Invalid),
        };
        if source_owner.id == destination_owner.id && source_owner != destination_owner {
            return Err(CoordinatorError::Invalid);
        }
        if trash {
            let (collision_view, collision) = d
                .reads
                .inventory(
                    &request.principal,
                    now,
                    &domain(&source_owner)?,
                    target_path.clone(),
                )
                .await
                .map_err(read_error)?;
            if collision_view.revision != view.revision {
                return Err(CoordinatorError::Precondition);
            }
            if selected.entry.version.is_directory()
                && collision
                    .iter()
                    .any(|b| b.logical_path == target_path.as_str())
            {
                let target = d
                    .reads
                    .resolve_path(
                        &request.principal,
                        now,
                        &domain(&source_owner)?,
                        target_path.clone(),
                    )
                    .await
                    .map_err(read_error)?;
                if target.entry.version.is_directory() {
                    merged = Some(target);
                }
            }
            before.extend(collision);
        }
        if !purge && parent.is_none() {
            let parent_path = target_path.parent().ok_or(CoordinatorError::Invalid)?;
            if !parent_path.is_root()
                && matches!(
                    classify(&parent_path).map_err(|_| CoordinatorError::Invalid)?,
                    Area::Active | Area::Trash
                )
            {
                match d
                    .reads
                    .resolve_path(
                        &request.principal,
                        now,
                        &domain(&destination_owner)?,
                        parent_path,
                    )
                    .await
                {
                    Ok(found) => parent = Some(found),
                    Err(StorageError::NotFound) => {}
                    Err(e) => return Err(read_error(e)),
                }
            }
        }
        let mut owners = BTreeMap::from([(source_owner.id.clone(), domain(&source_owner)?)]);
        owners.insert(destination_owner.id.clone(), domain(&destination_owner)?);
        let target = Place {
            owner: destination_owner.id.clone(),
            path: target_path.clone(),
        };
        let operation = match command {
            FileCommand::Move { .. } => Command::Move {
                source: source_place,
                target,
            },
            FileCommand::Copy { .. } => Command::Copy {
                source: source_place,
                target,
            },
            FileCommand::Trash(_) => Command::Trash {
                source: source_place,
            },
            FileCommand::Restore { .. } => Command::Restore {
                source: source_place,
                target,
            },
            FileCommand::Purge(_) => Command::Purge {
                source: source_place,
            },
            _ => return Err(CoordinatorError::Invalid),
        };
        let staged = d
            .stager
            .stage(
                &request.principal,
                now,
                owners,
                operation,
                |at| (self.local_time)(at),
                None,
            )
            .await?;
        let mut new_paths: BTreeMap<(String, String), OwnerRef> = BTreeMap::new();
        if copy {
            for binding in &before {
                let suffix = binding
                    .logical_path
                    .strip_prefix(source_path.as_str())
                    .ok_or(CoordinatorError::Invalid)?;
                new_paths.insert(
                    (
                        destination_owner.id.clone(),
                        format!("{}{suffix}", target_path.as_str()),
                    ),
                    destination_owner.clone(),
                );
            }
        }
        for change in &staged.publication.changes {
            if let StorageChange::MakeDirectory { path: physical } = change {
                for owner in &staged.owners {
                    if let Some(relative) = physical
                        .strip_prefix(&owner.location.relative_directory)
                        .filter(|s| s.starts_with('/'))
                    {
                        let logical = path(relative)?;
                        if matches!(
                            classify(&logical).map_err(|_| CoordinatorError::Invalid)?,
                            Area::Active | Area::Trash
                        ) {
                            let owner_ref = if owner.owner == domain(&source_owner)? {
                                source_owner.clone()
                            } else {
                                destination_owner.clone()
                            };
                            new_paths.insert((owner_ref.id.clone(), relative.into()), owner_ref);
                        }
                    }
                }
            }
        }
        let mut created = Vec::new();
        for ((_, path), owner) in new_paths {
            created.push(NewBinding {
                id: d
                    .control
                    .allocate_file_identity()
                    .await
                    .map_err(control_error)?,
                owner,
                path,
            });
        }
        if before.len() + created.len() > 256 {
            return Err(CoordinatorError::Busy);
        }
        let result_id = if let Some(target) = &merged {
            target.entry.binding.id.clone()
        } else if copy {
            created
                .iter()
                .find(|c| c.owner == destination_owner && c.path == target_path.as_str())
                .ok_or(CoordinatorError::Invalid)?
                .id
                .clone()
        } else {
            selected.entry.binding.id.clone()
        };
        let parent_binding = parent.as_ref().map(|p| p.entry.binding.clone());
        selections.push(selected);
        selections.extend(parent);
        selections.extend(merged);
        Ok((
            staged,
            Effect::Native(NativeEffect {
                before,
                created,
                result_id,
                parent: parent_binding,
                purge,
            }),
        ))
    }
}
