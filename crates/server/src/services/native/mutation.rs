use super::{plan::Plan, *};
use openmis_compatibility::openbis_7_0::{
    definitions,
    lifecycle::LifecycleWriter,
    mutations::{OrganizationWriter, ResearchWriter},
    records::RecordKind,
    relations::{RelationReader, RelationWriter},
    storage::DatasetCreatedNotification,
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
    operation::OperationRequest,
};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) struct NativeMutation {
    pub services: NativeServices,
    pub request: OperationRequest,
    pub plan: Option<Plan>,
    pub notification: Option<DatasetCreatedNotification>,
    pub guidance: Option<crate::services::process_guidance::Observation>,
    pub authorization: Option<serde_json::Value>,
}
impl NativeMutation {
    fn creates_dataset(&self) -> bool {
        self.request.identity.operation_id == "create_entity"
            && self.request.identity.target == "records:datasets"
    }
    async fn command(&mut self, v: &mut Validation) -> Result<commands::Command, CoordinatorError> {
        let s = &self.services;
        let target = commands::target(&self.request).map_err(failure)?;
        let c = v.connection(&s.settings.main_resource)?;
        let current = if let Some(target) = &target
            && let Some(id) = &target.id
        {
            Some(
                s.reader(s.publication.clone())?
                    .transaction_record(c, &self.request.principal, target.kind, id)
                    .await
                    .map_err(read_failure)?,
            )
        } else {
            None
        };
        let type_code = current
            .as_ref()
            .and_then(commands::current_type)
            .or_else(|| {
                self.request
                    .identity
                    .payload
                    .get("type_code")
                    .and_then(serde_json::Value::as_str)
            });
        let definition = if let (Some(target), Some(code)) = (&target, type_code) {
            Some(
                definitions::entity_type_in(
                    c,
                    commands::metadata_kind(target.kind).map_err(failure)?,
                    code,
                )
                .await
                .map_err(|_| CoordinatorError::Unavailable)?
                .ok_or_else(|| failure(MutationError::Invalid))?
                .entity,
            )
        } else {
            None
        };
        let mut native_request = self.request.clone();
        if self
            .request
            .identity
            .payload
            .get("process_context")
            .is_some()
        {
            let guidance = s
                .guidance
                .as_ref()
                .ok_or_else(|| CoordinatorError::Business("unsupported_process_context".into()))?;
            let target = target.as_ref().ok_or(CoordinatorError::Invalid)?;
            self.guidance = guidance
                .observe(
                    &self.request,
                    target.kind,
                    type_code.unwrap_or(""),
                    c,
                    &s.access,
                )
                .await?;
            if self.guidance.is_none() {
                return Err(CoordinatorError::Invalid);
            }
            // The context remains in the durable request identity. Only the
            // native adapter payload omits this control-owned field, after the
            // worker has installed mandatory commit validation and provenance.
            native_request
                .identity
                .payload
                .as_object_mut()
                .ok_or(CoordinatorError::Invalid)?
                .remove("process_context");
        }
        commands::decode(
            &native_request,
            current.as_ref(),
            definition.as_ref(),
            s.settings.default_datastore.as_deref(),
        )
        .map_err(failure)
    }
}
impl Mutation for NativeMutation {
    fn receipt_authorization(&self) -> Option<serde_json::Value> {
        self.authorization.clone()
    }
    fn databases(&self) -> Vec<String> {
        let mut databases = vec![self.services.settings.main_resource.clone()];
        if self.creates_dataset()
            && let Some(messages) = &self.services.settings.messages
        {
            databases.push(messages.resource.clone());
        }
        databases
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let command = self.command(v).await?;
        let s = &self.services;
        if self.creates_dataset() && s.settings.messages.is_none() {
            return Err(failure(MutationError::Unsupported));
        }
        let c = v.connection(&s.settings.main_resource)?;
        let actor = &self.request.principal;
        let plan = match command {
            commands::Command::Organization(command) => Plan::Organization(Box::new(
                OrganizationWriter::new(s.access.clone(), s.reader(s.publication.clone())?)
                    .with_native_rules(s.settings.rules.clone())
                    .validate_in(c, actor, command)
                    .await
                    .map_err(failure)?,
            )),
            commands::Command::Create(command) => Plan::Creation(Box::new(
                ResearchWriter::new(s.access.clone(), s.reader(s.publication.clone())?)
                    .with_native_rules(s.settings.rules.clone())
                    .create_in(c, actor, command)
                    .await
                    .map_err(failure)?,
            )),
            commands::Command::Update(command) => Plan::Research(Box::new(
                ResearchWriter::new(s.access.clone(), s.reader(s.publication.clone())?)
                    .with_native_rules(s.settings.rules.clone())
                    .update_in(c, actor, command)
                    .await
                    .map_err(failure)?,
            )),
            commands::Command::Relation(command) => Plan::Relation(Box::new(
                RelationWriter::new(
                    s.pool.clone(),
                    s.access.clone(),
                    s.publication.clone(),
                    s.settings.reads,
                )
                .map_err(read_failure)?
                .validate_in(c, actor, command)
                .await
                .map_err(failure)?,
            )),
            commands::Command::Lifecycle(command) => Plan::Lifecycle(Box::new(
                LifecycleWriter::new(s.access.clone(), s.reader(s.publication.clone())?)
                    .validate_in(c, actor, command)
                    .await
                    .map_err(failure)?,
            )),
        };
        if let Some(guidance) = &mut self.guidance {
            guidance
                .recheck(
                    v.connection(&s.settings.main_resource)?,
                    &s.access,
                    actor,
                    s.settings.reads.max_native_bytes,
                )
                .await?;
            guidance
                .restrict_field_feedback(v.connection(&s.settings.main_resource)?)
                .await?;
        }
        self.authorization =
            Some(visibility::capture(v.connection(&s.settings.main_resource)?, &plan).await?);
        let mut allocated_ids = plan.allocations();
        if self.creates_dataset() {
            let messages = s
                .settings
                .messages
                .as_ref()
                .ok_or(CoordinatorError::Invalid)?;
            let Plan::Creation(creation) = &plan else {
                return Err(CoordinatorError::Invalid);
            };
            let notification = DatasetCreatedNotification::prepare_in(
                v.connection(&messages.resource)?,
                messages.identity.clone(),
                creation.code(),
            )
            .await
            .map_err(failure)?;
            allocated_ids.extend(notification.allocated_ids().iter().cloned());
            self.notification = Some(notification);
        }
        let result = MutationPlan {
            allocated_ids,
            targets: vec![plan.target()],
            storage_trees: Default::default(),
            publication_scopes: plan.scopes(),
            storage: BTreeMap::new(),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let s = &self.services;
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply(writes.connection(&s.settings.main_resource)?)
            .await?;
        if let Some(notification) = &mut self.notification {
            notification
                .apply_in(
                    writes.connection(
                        &s.settings
                            .messages
                            .as_ref()
                            .ok_or(CoordinatorError::Invalid)?
                            .resource,
                    )?,
                )
                .await
                .map_err(failure)?;
        }
        let operation_id = writes.operation_id().to_owned();
        let epoch = writes.epoch();
        let barrier = writes.receipt_barrier(&s.publication);
        let c = writes.connection(&s.settings.main_resource)?;
        let deleting = matches!(
            self.request.identity.operation_id.as_str(),
            "delete_entity" | "delete_relation"
        );
        let (body, identity) = if deleting {
            let kind = plan.kind().map_or("relation", RecordKind::name);
            (
                json!({"kind":"deletion","value":{"target_type":kind,"target_id":plan.id(),"purged":plan.kind().is_none_or(|k|matches!(k,RecordKind::Spaces|RecordKind::Projects))}}),
                json!({"kind":"deletion","id":plan.id()}),
            )
        } else if let Some(kind) = plan.kind() {
            let record = s
                .reader(barrier)?
                .transaction_record(c, &self.request.principal, kind, plan.id())
                .await
                .map_err(read_failure)?;
            if let Some(observation) = &self.guidance {
                observation.validate_result(&record)?;
                s.guidance
                    .as_ref()
                    .ok_or(CoordinatorError::Invalid)?
                    .seal(&operation_id, epoch, observation, &record)
                    .await?;
            }
            let entity =
                representation::entity(&record).map_err(|_| CoordinatorError::Verification)?;
            (
                json!({"kind":"entity","value":entity}),
                json!({"kind":"entity","id":record.id(),"revision":record.revision()}),
            )
        } else {
            let relation =
                RelationReader::new(s.pool.clone(), s.access.clone(), barrier, s.settings.reads)
                    .map_err(read_failure)?
                    .transaction_relation(c, &self.request.principal, plan.id())
                    .await
                    .map_err(read_failure)?;
            let value =
                representation::relation(&relation).map_err(|_| CoordinatorError::Verification)?;
            (
                json!({"kind":"relation","value":value}),
                json!({"kind":"relation","id":relation.id,"revision":relation.revision}),
            )
        };
        let result = dto::OperationResult::from_json(&body.to_string())
            .map_err(|_| CoordinatorError::Verification)?;
        Ok(CommitResult {
            body: result
                .to_json()
                .map_err(|_| CoordinatorError::Verification)?,
            identity,
        })
    }
    async fn before_prepare(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        let s = &self.services;
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck(writes.connection(&s.settings.main_resource)?, &s.access)
            .await?;
        if let Some(guidance) = &self.guidance {
            guidance
                .recheck(
                    writes.connection(&s.settings.main_resource)?,
                    &s.access,
                    &self.request.principal,
                    s.settings.reads.max_native_bytes,
                )
                .await?;
        }
        if let Some(notification) = &self.notification {
            notification
                .recheck_in(
                    writes.connection(
                        &s.settings
                            .messages
                            .as_ref()
                            .ok_or(CoordinatorError::Invalid)?
                            .resource,
                    )?,
                )
                .await
                .map_err(failure)?;
        }
        Ok(())
    }
}
