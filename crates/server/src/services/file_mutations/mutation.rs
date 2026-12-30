use super::super::{
    entity_files::representation,
    files::{ResolvedEntry, file_revision},
    native::{failure, visibility},
};
use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
    file_extensions::{AnnotationUpdate, ExtensionEffect, ExtensionIntent},
    file_identities::BindingChange,
    file_mutations::{FORMAT, FileMutationIntent},
};
use serde_json::json;

impl FileMutation {
    async fn recheck_selection(&self) -> Result<(), CoordinatorError> {
        let control = &self.services.deps.control;
        for selected in &self.selections {
            let entry = &selected.entry;
            if control
                .file_binding(&entry.binding.id)
                .await
                .map_err(control_error)?
                .as_ref()
                != Some(&entry.binding)
                || control
                    .file_annotation(&entry.binding.owner, &entry.binding.id)
                    .await
                    .map_err(control_error)?
                    .as_ref()
                    .map(|a| &a.revision)
                    != entry.annotation.as_ref().map(|a| &a.revision)
            {
                return Err(CoordinatorError::Precondition);
            }
        }
        if let Effect::Native(effect) = &self.effect {
            for binding in &effect.before {
                if control
                    .file_binding(&binding.id)
                    .await
                    .map_err(control_error)?
                    .as_ref()
                    != Some(binding)
                {
                    return Err(CoordinatorError::Precondition);
                }
            }
        }
        Ok(())
    }
    async fn result(
        &self,
        w: &WriteSet,
    ) -> Result<(CommitResult, Vec<ObjectCheck>), CoordinatorError> {
        let d = &self.services.deps;
        let mut objects = Vec::new();
        let extension = match &self.effect {
            Effect::Native(effect) => return self.native_result(w, effect).await,
            Effect::Annotation { content } => {
                let selected = self.selections.first().ok_or(CoordinatorError::Invalid)?;
                let entry = &selected.entry;
                let tree = selected
                    .view
                    .tree
                    .as_ref()
                    .ok_or(CoordinatorError::Invalid)?;
                let mut value: Value = serde_json::from_str(
                    &representation::entry(
                        &selected.view,
                        entry,
                        selected.parent.as_ref().map(|p| p.id.as_str()),
                    )
                    .map_err(read_error)?
                    .to_json()
                    .map_err(|_| CoordinatorError::Invalid)?,
                )
                .map_err(|_| CoordinatorError::Invalid)?;
                value["revision"] = json!(
                    file_revision(&entry.binding, tree, Some(w.operation_id()))
                        .map_err(read_error)?
                );
                value["description"] = json!(content.description);
                value["metadata"] = json!(content.metadata.to_string());
                value["annotation_modified"] = json!({"actor_id":self.request.principal,"at":null});
                objects.push(ObjectCheck {
                    path: format!("{}{}", tree.root(), entry.binding.logical_path),
                    before: Some(entry.binding.object_key.clone()),
                    after: Some(entry.binding.object_key.clone()),
                });
                ExtensionIntent {
                    effect: ExtensionEffect::Annotation(AnnotationUpdate {
                        owner: entry.binding.owner.clone(),
                        file_id: entry.binding.id.clone(),
                        previous_revision: entry.annotation.as_ref().map(|a| a.revision.clone()),
                        content: content.clone(),
                    }),
                    result_body: json!({"kind":"entity_file","value":value}).to_string(),
                    result_identity: json!({"kind":"entity_file","id":entry.binding.id}),
                }
            }
            Effect::Snapshot(manifest) => ExtensionIntent::snapshot(
                manifest.clone(),
                w.operation_id(),
                &self.request.principal,
            )
            .map_err(control_error)?,
            Effect::DeleteSnapshot(snapshot) => {
                ExtensionIntent::delete_snapshot(snapshot).map_err(control_error)?
            }
            Effect::Directory {
                id,
                owner,
                path,
                parent,
            } => {
                let tickets = d.control.participants(w.operation_id(), w.epoch()).await?;
                let ticket = tickets
                    .iter()
                    .find(|t| t.resource() == d.storage.resource())
                    .ok_or(CoordinatorError::Invalid)?;
                let projection = d.storage.admitted_projection(ticket).await?;
                let location = self
                    .plan
                    .as_ref()
                    .ok_or(CoordinatorError::Invalid)?
                    .owners()
                    .iter()
                    .find(|o| o.owner().id == owner.id)
                    .ok_or(CoordinatorError::Invalid)?
                    .location();
                let physical = format!("{}{path}", location.relative_directory);
                let tree = projection
                    .after
                    .iter()
                    .find(|t| t.entries().contains_key(&physical))
                    .ok_or(CoordinatorError::Invalid)?
                    .subtree(&location.relative_directory)?;
                let object = projection
                    .objects
                    .get(&physical)
                    .ok_or(CoordinatorError::Invalid)?;
                let binding = FileBinding {
                    id: id.clone(),
                    owner: owner.clone(),
                    resource: d.storage.resource().into(),
                    logical_path: path.clone(),
                    object_key: object.key(),
                };
                let version = tree
                    .entries()
                    .get(&physical)
                    .ok_or(CoordinatorError::Invalid)?
                    .clone();
                if tree.modified_unix_millis(&physical).is_none() {
                    return Err(CoordinatorError::Verification);
                }
                let revision = file_revision(&binding, &tree, None).map_err(read_error)?;
                let entry = ResolvedEntry {
                    binding: binding.clone(),
                    version,
                    annotation: None,
                    revision,
                };
                let file =
                    representation::entry_in(&tree, &entry, parent.as_ref().map(|p| p.id.as_str()))
                        .map_err(read_error)?;
                let value: Value =
                    serde_json::from_str(&file.to_json().map_err(|_| CoordinatorError::Invalid)?)
                        .map_err(|_| CoordinatorError::Invalid)?;
                d.control
                    .stage_file_bindings(
                        w.operation_id(),
                        w.epoch(),
                        &[BindingChange {
                            before: None,
                            after: Some(binding.clone()),
                        }],
                    )
                    .await
                    .map_err(control_error)?;
                objects.push(ObjectCheck {
                    path: physical,
                    before: None,
                    after: Some(binding.object_key),
                });
                return Ok((
                    CommitResult {
                        body: json!({"kind":"entity_file","value":value}).to_string(),
                        identity: json!({"kind":"entity_file","id":id}),
                    },
                    objects,
                ));
            }
        };
        d.control
            .stage_file_extension(w.operation_id(), w.epoch(), &extension)
            .await
            .map_err(control_error)?;
        Ok((
            CommitResult {
                body: extension.result_body,
                identity: extension.result_identity,
            },
            objects,
        ))
    }
}
impl Mutation for FileMutation {
    fn databases(&self) -> Vec<String> {
        self.services.deps.catalog.databases()
    }
    fn receipt_authorization(&self) -> Option<Value> {
        self.authorization.clone()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        self.recheck_selection().await?;
        let d = &self.services.deps;
        let staged = self.staged.take().ok_or(CoordinatorError::Invalid)?;
        let plan = d
            .catalog
            .prepare(v, &self.request.principal, staged.owners)
            .await?;
        for owner in plan.owners() {
            if staged.observations.get(&owner.owner().id).is_none_or(|o| {
                owner.observation_revision().map_err(failure).as_ref() != Ok(&o.native_revision)
            }) {
                return Err(CoordinatorError::Precondition);
            }
        }
        self.authorization = Some(
            visibility::capture_scopes(
                v.connection(&d.native.settings.main_resource)?,
                plan.owners().first().map(|o| o.receipt_scope()),
                plan.publication_scopes().to_vec(),
            )
            .await?,
        );
        let mut allocated_ids = plan.allocated_ids().to_vec();
        let mut targets = vec![self.request.identity.target.clone()];
        match &self.effect {
            Effect::Directory { id, .. } => {
                allocated_ids.push(id.clone());
                targets.push(format!("entity-file:{id}"));
            }
            Effect::Snapshot(manifest) => {
                allocated_ids.push(manifest.id.clone());
                targets.push(format!("snapshot:{}", manifest.id));
            }
            Effect::Native(effect) => {
                allocated_ids.extend(effect.created.iter().map(|b| b.id.clone()));
                targets.extend(
                    effect
                        .before
                        .iter()
                        .map(|b| format!("entity-file:{}", b.id)),
                );
                targets.extend(
                    effect
                        .created
                        .iter()
                        .map(|b| format!("entity-file:{}", b.id)),
                );
            }
            _ => {}
        }
        let mut scopes = plan.publication_scopes().to_vec();
        targets.sort();
        targets.dedup();
        scopes.push(self.request.identity.target.clone());
        scopes.push("native:pathinfo".into());
        self.plan = Some(plan);
        Ok(MutationPlan {
            allocated_ids,
            targets,
            publication_scopes: scopes,
            storage: BTreeMap::from([(staged.resource.clone(), staged.publication.changes)]),
            storage_trees: BTreeMap::from([(staged.resource, staged.publication.trees)]),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.plan
            .as_mut()
            .ok_or(CoordinatorError::Invalid)?
            .apply(w)
            .await?;
        let (result, objects) = self.result(w).await?;
        dto::OperationResult::from_json(&result.body)
            .map_err(|_| CoordinatorError::Verification)?;
        let input = VerificationInput {
            catalog: self
                .plan
                .as_ref()
                .ok_or(CoordinatorError::Invalid)?
                .verification()?,
            objects,
            bindings: self
                .services
                .deps
                .control
                .file_binding_intent(w.operation_id())
                .await
                .map_err(control_error)?
                .unwrap_or_default(),
            snapshot: if let Effect::Snapshot(manifest) = &self.effect {
                Some(SnapshotCheck {
                    manifest: manifest.clone(),
                    root: self
                        .plan
                        .as_ref()
                        .ok_or(CoordinatorError::Invalid)?
                        .owners()
                        .iter()
                        .find(|o| o.owner().id == manifest.owner.id)
                        .ok_or(CoordinatorError::Invalid)?
                        .location()
                        .relative_directory
                        .clone(),
                })
            } else {
                None
            },
        };
        self.services
            .deps
            .control
            .stage_file_mutation(
                w.operation_id(),
                w.epoch(),
                &FileMutationIntent {
                    format: FORMAT.into(),
                    resource: self.services.resource().into(),
                    verification: serde_json::to_value(input)
                        .map_err(|_| CoordinatorError::Invalid)?,
                    result_body: result.body.clone(),
                    result_identity: result.identity.clone(),
                },
            )
            .await
            .map_err(control_error)?;
        Ok(result)
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.recheck_selection().await?;
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck(w)
            .await
    }
}
