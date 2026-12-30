use super::super::{
    entity_files::representation,
    files::{ResolvedEntry, file_revision},
};
use super::*;
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use openmis_contracts::Wire;
use openmis_coordination::{
    coordinator::{CommitResult, WriteSet},
    file_identities::BindingChange,
};
use serde_json::json;

impl FileMutation {
    pub(super) async fn native_result(
        &self,
        w: &WriteSet,
        effect: &NativeEffect,
    ) -> Result<(CommitResult, Vec<ObjectCheck>), CoordinatorError> {
        let d = &self.services.deps;
        let tickets = d.control.participants(w.operation_id(), w.epoch()).await?;
        let ticket = tickets
            .iter()
            .find(|t| t.resource() == d.storage.resource())
            .ok_or(CoordinatorError::Invalid)?;
        let projection = d.storage.admitted_projection(ticket).await?;
        let owners = self
            .plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .owners();
        let location = |owner: &OwnerRef| {
            let requested = super::preparation::domain(owner).ok()?;
            owners
                .iter()
                .find(|o| o.owner() == &requested)
                .map(|o| o.location())
        };
        let physical = |b: &FileBinding| -> Result<String, CoordinatorError> {
            Ok(format!(
                "{}{}",
                location(&b.owner)
                    .ok_or(CoordinatorError::Invalid)?
                    .relative_directory,
                b.logical_path
            ))
        };
        let mut visible = BTreeMap::new();
        for owner in owners {
            let owner_ref = OwnerRef {
                kind: match owner.owner().kind {
                    openmis_domain::entities::mutations::RecordClass::Object => "objects",
                    openmis_domain::entities::mutations::RecordClass::Collection => "collections",
                    _ => return Err(CoordinatorError::Invalid),
                }
                .into(),
                id: owner.owner().id.clone(),
            };
            for (p, object) in &projection.objects {
                let Some(relative) = p
                    .strip_prefix(&owner.location().relative_directory)
                    .filter(|s| s.starts_with('/'))
                else {
                    continue;
                };
                if matches!(
                    classify(&super::preparation::path(relative)?)
                        .map_err(|_| CoordinatorError::Invalid)?,
                    Area::Active | Area::Trash
                ) && visible
                    .insert(object.key(), (owner_ref.clone(), relative.to_owned()))
                    .is_some()
                {
                    return Err(CoordinatorError::Verification);
                }
            }
        }
        let mut changes = Vec::new();
        for before in &effect.before {
            let after = visible
                .get(&before.object_key)
                .map(|(owner, path)| FileBinding {
                    id: before.id.clone(),
                    owner: owner.clone(),
                    resource: before.resource.clone(),
                    logical_path: path.clone(),
                    object_key: before.object_key.clone(),
                });
            if after.as_ref() != Some(before) {
                changes.push(BindingChange {
                    before: Some(before.clone()),
                    after,
                });
            }
        }
        for created in &effect.created {
            let root = &location(&created.owner)
                .ok_or(CoordinatorError::Invalid)?
                .relative_directory;
            let p = format!("{root}{}", created.path);
            if projection
                .before
                .iter()
                .any(|t| t.entries().contains_key(&p))
            {
                return Err(CoordinatorError::Precondition);
            }
            let object = projection
                .objects
                .get(&p)
                .ok_or(CoordinatorError::Invalid)?;
            changes.push(BindingChange {
                before: None,
                after: Some(FileBinding {
                    id: created.id.clone(),
                    owner: created.owner.clone(),
                    resource: d.storage.resource().into(),
                    logical_path: created.path.clone(),
                    object_key: object.key(),
                }),
            });
        }
        if changes.is_empty() {
            return Err(CoordinatorError::Precondition);
        }
        let mut paths = BTreeMap::new();
        let before_keys = effect
            .before
            .iter()
            .map(|b| Ok((physical(b)?, b.object_key.clone())))
            .collect::<Result<BTreeMap<_, _>, CoordinatorError>>()?;
        for change in &changes {
            for binding in change.before.iter().chain(change.after.iter()) {
                let p = physical(binding)?;
                paths.insert(
                    p.clone(),
                    ObjectCheck {
                        before: before_keys.get(&p).cloned(),
                        after: projection.objects.get(&p).map(|o| o.key()),
                        path: p,
                    },
                );
            }
        }
        let result = if effect.purge {
            if changes.iter().any(|c| c.after.is_some()) {
                return Err(CoordinatorError::Verification);
            }
            CommitResult { body: json!({"kind":"deletion","value":{"target_type":"entity_file","target_id":effect.result_id,"purged":true}}).to_string(), identity: json!({"kind":"deletion","id":effect.result_id}) }
        } else {
            let binding = changes
                .iter()
                .filter_map(|c| c.after.as_ref())
                .find(|b| b.id == effect.result_id)
                .or_else(|| {
                    effect.before.iter().find(|b| {
                        b.id == effect.result_id
                            && visible
                                .get(&b.object_key)
                                .is_some_and(|(o, p)| o == &b.owner && p == &b.logical_path)
                    })
                })
                .ok_or(CoordinatorError::Verification)?;
            let p = physical(binding)?;
            let root = &location(&binding.owner)
                .ok_or(CoordinatorError::Invalid)?
                .relative_directory;
            let tree = projection
                .after
                .iter()
                .find(|t| t.entries().contains_key(&p))
                .ok_or(CoordinatorError::Verification)?
                .subtree(root)?;
            let version = tree
                .entries()
                .get(&p)
                .ok_or(CoordinatorError::Verification)?
                .clone();
            // A native directory merge changes its OS timestamp after decision.
            // Its sealed receipt keeps that unknown attribution null; structural
            // revisions still match the completed native tree exactly.
            let annotation = self
                .selections
                .iter()
                .find(|s| s.entry.binding.id == binding.id)
                .and_then(|s| s.entry.annotation.clone());
            let revision = file_revision(
                binding,
                &tree,
                annotation.as_ref().map(|a| a.revision.as_str()),
            )
            .map_err(read_error)?;
            let parent_path = super::preparation::path(&binding.logical_path)?
                .parent()
                .ok_or(CoordinatorError::Invalid)?;
            let parent = effect
                .parent
                .as_ref()
                .filter(|p| p.owner == binding.owner && p.logical_path == parent_path.as_str())
                .or_else(|| {
                    changes.iter().filter_map(|c| c.after.as_ref()).find(|b| {
                        b.owner == binding.owner && b.logical_path == parent_path.as_str()
                    })
                });
            if !parent_path.is_root()
                && matches!(
                    classify(&parent_path).map_err(|_| CoordinatorError::Invalid)?,
                    Area::Active | Area::Trash
                )
                && parent.is_none()
            {
                return Err(CoordinatorError::Verification);
            }
            let entry = ResolvedEntry {
                binding: binding.clone(),
                version,
                annotation,
                revision,
            };
            let file = representation::entry_in(&tree, &entry, parent.map(|p| p.id.as_str()))
                .map_err(read_error)?;
            let value: Value =
                serde_json::from_str(&file.to_json().map_err(|_| CoordinatorError::Invalid)?)
                    .map_err(|_| CoordinatorError::Invalid)?;
            CommitResult {
                body: json!({"kind":"entity_file","value":value}).to_string(),
                identity: json!({"kind":"entity_file","id":binding.id}),
            }
        };
        d.control
            .stage_file_bindings(w.operation_id(), w.epoch(), &changes)
            .await
            .map_err(control_error)?;
        Ok((result, paths.into_values().collect()))
    }
}
