use super::*;
use crate::services::native::visibility;
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
    transfers::PublicationIntent,
};

impl AfsTransferMutation {
    async fn recheck_selection(&self) -> Result<(), CoordinatorError> {
        let Some(selected) = &self.selection else {
            return Ok(());
        };
        let control = &self.services.deps.control;
        let entry = &selected.entry;
        if control
            .file_binding(&entry.binding.id)
            .await
            .map_err(control_error)?
            .as_ref()
            != Some(&entry.binding)
        {
            return Err(CoordinatorError::Precondition);
        }
        let annotation = control
            .file_annotation(&entry.binding.owner, &entry.binding.id)
            .await
            .map_err(control_error)?;
        if annotation.as_ref().map(|a| &a.revision)
            != entry.annotation.as_ref().map(|a| &a.revision)
        {
            return Err(CoordinatorError::Precondition);
        }
        Ok(())
    }
}
impl Mutation for AfsTransferMutation {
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
            let observed = staged
                .observations
                .get(&owner.owner().id)
                .ok_or(CoordinatorError::Invalid)?;
            if owner.observation_revision().map_err(failure)? != observed.native_revision {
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
        let mut allocated = plan.allocated_ids().to_vec();
        allocated.extend(
            self.changes
                .iter()
                .filter(|c| c.before.is_none())
                .filter_map(|c| c.after.as_ref().map(|a| a.id.clone())),
        );
        let mut targets = vec![self.request.identity.target.clone()];
        targets.extend(
            self.resources
                .iter()
                .map(|r| format!("entity-file:{}", r.id)),
        );
        if let Some(selected) = &self.selection {
            targets.push(format!("entity-file:{}", selected.entry.binding.id));
        }
        targets.sort();
        targets.dedup();
        let mut scopes = plan.publication_scopes().to_vec();
        scopes.push(self.request.identity.target.clone());
        scopes.push("native:pathinfo".into());
        let result = MutationPlan {
            allocated_ids: allocated,
            targets,
            publication_scopes: scopes,
            storage: BTreeMap::from([(staged.resource.clone(), staged.publication.changes)]),
            storage_trees: BTreeMap::from([(staged.resource, staged.publication.trees)]),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let d = &self.services.deps;
        d.control
            .bind_transfer_operation(w.operation_id(), w.epoch(), (self.services.clock)())
            .await
            .map_err(transfer_error)?;
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply(w).await?;
        d.control
            .stage_file_bindings(w.operation_id(), w.epoch(), &self.changes)
            .await
            .map_err(control_error)?;
        let input = VerificationInput {
            catalog: plan.verification()?,
            paths: std::mem::take(&mut self.paths),
        };
        d.control
            .stage_transfer_publication(
                w.operation_id(),
                w.epoch(),
                &PublicationIntent {
                    transfer_id: self.transfer.id.clone(),
                    resources: self.resources.clone(),
                    format: FORMAT.into(),
                    verification: serde_json::to_value(input)
                        .map_err(|_| CoordinatorError::Invalid)?,
                },
            )
            .await
            .map_err(transfer_error)?;
        super::super::verified::receipt(
            &d.control,
            &self.transfer,
            w.operation_id(),
            self.resources.clone(),
        )
        .await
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
