use super::*;
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_compatibility::openbis_7_0::{
    access_mutations::{AccessWriter, PlannedAccess, get_in},
    records::{ACCESS_RESOURCE, ReadBarrier},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, Execution, Mutation, MutationPlan, ResultVerifier, Validation,
        Verification, WriteSet,
    },
    jobs::{JobClaim, JobQueue},
    operation::Outcome,
};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

pub struct AccessMutation {
    pub(super) services: AccessMutationServices,
    pub(super) request: OperationRequest,
    pub(super) plan: Option<PlannedAccess>,
    pub(super) authorization: Option<Value>,
}
impl Mutation for AccessMutation {
    fn databases(&self) -> Vec<String> {
        vec![self.services.native.settings.main_resource.clone()]
    }
    fn receipt_authorization(&self) -> Option<Value> {
        self.authorization.clone()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let command = commands::decode(&self.request, &self.services.bindings).map_err(failure)?;
        let native = &self.services.native;
        let plan = AccessWriter::new(native.access.clone())
            .validate_in(
                v.connection(&native.settings.main_resource)?,
                &self.request.principal,
                command,
            )
            .await
            .map_err(failure)?;
        let scope = plan.authorization_scope();
        self.authorization = Some(
            json!({"version":1,"resources":[{"space_id":scope.space_id,"project_id":scope.project_id,"is_internal":false}],"targets":[]}),
        );
        let result = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets: vec![commands::target(plan.kind(), plan.id())],
            storage_trees: Default::default(),
            publication_scopes: plan.publication_scopes().to_vec(),
            storage: BTreeMap::new(),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply_in(w.connection(&self.services.native.settings.main_resource)?)
            .await
            .map_err(failure)?;
        let (body, identity) = if let Some(record) = plan.record() {
            let value = self.services.value(record);
            (
                json!({"kind":record.kind.name(),"value":value}),
                json!({"kind":record.kind.name(),"id":record.id,"revision":record.revision}),
            )
        } else {
            (
                json!({"kind":"deletion","value":{"target_type":plan.kind().name(),"target_id":plan.id(),"purged":true}}),
                json!({"kind":"deletion","id":plan.id()}),
            )
        };
        let body = dto::OperationResult::from_json(&body.to_string())
            .and_then(|v| v.to_json())
            .map_err(|_| CoordinatorError::Verification)?;
        Ok(CommitResult { body, identity })
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        let native = &self.services.native;
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(
                w.connection(&native.settings.main_resource)?,
                &native.access,
            )
            .await
            .map_err(failure)
    }
}
impl ResultVerifier for AccessMutationServices {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if !OPERATIONS.contains(&v.operation.operation_id.as_str()) {
            return Err(CoordinatorError::Verification);
        }
        if v.outcome == Outcome::Abort {
            return Ok(());
        }
        let body = v.result_body.ok_or(CoordinatorError::Verification)?;
        dto::OperationResult::from_json(body).map_err(|_| CoordinatorError::Verification)?;
        let expected: Value =
            serde_json::from_str(body).map_err(|_| CoordinatorError::Verification)?;
        let deleting = v.operation.operation_id.starts_with("delete_");
        let kind = match v.operation.operation_id.rsplit('_').next() {
            Some("identity") => AccessKind::Identity,
            Some("group") => AccessKind::Group,
            Some("membership") => AccessKind::Membership,
            Some("grant") => AccessKind::Grant,
            _ => return Err(CoordinatorError::Verification),
        };
        let value = &expected["value"];
        let id = value[if deleting { "target_id" } else { "id" }]
            .as_str()
            .ok_or(CoordinatorError::Verification)?;
        if v.operation.targets != vec![commands::target(kind, id)]
            || expected["kind"] != if deleting { "deletion" } else { kind.name() }
        {
            return Err(CoordinatorError::Verification);
        }
        let identity = if deleting {
            json!({"kind":"deletion","id":id})
        } else {
            json!({"kind":kind.name(),"id":id,"revision":value["revision"]})
        };
        if v.result_identity != Some(&identity) {
            return Err(CoordinatorError::Verification);
        }
        let barrier = self.native.publication.verification_barrier(v);
        let permit = barrier
            .enter(vec![ACCESS_RESOURCE.into()])
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        let mut tx = self
            .native
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let actual = get_in(&mut tx, kind, id).await.map_err(failure)?;
        if deleting {
            if actual.is_some() || value["target_type"] != kind.name() || value["purged"] != true {
                return Err(CoordinatorError::Verification);
            }
            if kind == AccessKind::Group {
                let event = v
                    .operation
                    .allocated_ids
                    .iter()
                    .find_map(|s| s.strip_prefix("public.event_id_seq:"))
                    .and_then(|s| s.parse::<i64>().ok())
                    .ok_or(CoordinatorError::Verification)?;
                let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM events WHERE id=$1 AND event_type='DELETION' AND entity_type='AUTHORIZATION_GROUP' AND identifiers=$2 AND description=$2 AND pers_id_registerer::text=$3)").bind(event).bind(id).bind(&v.operation.principal).fetch_one(&mut *tx).await.map_err(|_|CoordinatorError::Unavailable)?;
                if !exists {
                    return Err(CoordinatorError::Verification);
                }
            }
        } else {
            let actual = actual.ok_or(CoordinatorError::Verification)?;
            // External mapping labels are retained receipt facts. Operator
            // configuration may change during recovery; native data may not.
            let mut retained = value.clone();
            if let Some(fields) = retained.as_object_mut() {
                fields.remove("provider_id");
                fields.remove("provider_subject");
            }
            if actual.value != retained {
                return Err(CoordinatorError::Verification);
            }
        }
        tx.commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        barrier
            .finish(permit)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        Ok(())
    }
}

pub struct AccessDispatcher {
    coordinator: Arc<Coordinator>,
    services: AccessMutationServices,
    kinds: Vec<String>,
}
impl AccessDispatcher {
    pub fn new(coordinator: Arc<Coordinator>, services: AccessMutationServices) -> Self {
        Self {
            coordinator,
            services,
            kinds: OPERATIONS.iter().map(|v| (*v).into()).collect(),
        }
    }
    async fn execute(&self, claim: &JobClaim) -> Result<Execution, CoordinatorError> {
        if !OPERATIONS.contains(&claim.kind()) {
            return Err(CoordinatorError::Invalid);
        }
        if let Some(execution) = self
            .coordinator
            .resume_existing_job(claim, &self.services)
            .await?
        {
            return Ok(execution);
        }
        let request = claim
            .request()
            .map_err(|_| CoordinatorError::Invalid)?
            .clone();
        let execution = self
            .coordinator
            .execute_job(claim, self.services.mutation(request), &self.services)
            .await?;
        if let Execution::Replay(record) = &execution
            && !record.state.terminal()
        {
            return self
                .coordinator
                .resume_decided(&record.id, &self.services)
                .await;
        }
        Ok(execution)
    }
}
impl JobDispatcher for AccessDispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        match self.execute(&claim).await {
            Ok(Execution::Resolved(proof)) => {
                self.services
                    .native
                    .publication
                    .publish(proof)
                    .await
                    .map_err(|_| WorkerError::QueueUnavailable)?;
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(record)) if record.state.terminal() => {
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(_) | Execution::Pending { .. }) => Ok(DispatchOutcome::Recovering),
            Err(CoordinatorError::Business(code)) => Ok(DispatchOutcome::Rejected(code)),
            Err(CoordinatorError::Invalid) => {
                Ok(DispatchOutcome::Rejected("invalid_request".into()))
            }
            Err(CoordinatorError::Precondition) => {
                Ok(DispatchOutcome::Rejected("precondition_failed".into()))
            }
            Err(CoordinatorError::Conflict) => Ok(DispatchOutcome::Rejected("conflict".into())),
            Err(CoordinatorError::StaleOwner) => Err(WorkerError::StaleOwnership),
            Err(_) => Err(WorkerError::QueueUnavailable),
        }
    }
}
