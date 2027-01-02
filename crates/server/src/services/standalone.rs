//! Standalone spaces use the same durable job, decision and publication protocol.
use super::representation::{attribution, typed};
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_compatibility::standalone::spaces;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    coordinator::{
        CommitResult, Coordinator, CoordinatorError as Error, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    jobs::{JobClaim, JobQueue},
    operation::{OperationRequest, Outcome},
    publication::Publication,
};
use openmis_domain::entities::organization::Space;
use serde_json::json;
use sqlx::PgPool;
use std::sync::Arc;

pub const RESOURCE: &str = "research";
pub const COLLECTION: &str = "standalone:spaces";

pub(super) fn entity(space: &Space) -> Result<dto::Entity, Error> {
    let created = attribution(
        Some(&space.created.actor_id),
        Some(space.created.at_unix_micros),
    )
    .map_err(|_| Error::Verification)?;
    typed(json!({"kind":"spaces","id":space.id,"code":space.code,"revision":space.revision,"lifecycle":"active","properties":{},"description":space.description,"created":created})).map_err(|_|Error::Verification)
}
fn result(space: &Space) -> Result<CommitResult, Error> {
    let body: dto::OperationResult =
        typed(json!({"kind":"entity","value":entity(space)?})).map_err(|_| Error::Verification)?;
    Ok(CommitResult {
        body: body.to_json().map_err(|_| Error::Verification)?,
        identity: json!({"kind":"entity","id":space.id,"revision":space.revision}),
    })
}
pub struct SpaceVerifier(pub PgPool);
impl ResultVerifier for SpaceVerifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), Error> {
        let op = v.operation;
        if op.operation_id != "create_entity" || op.target != COLLECTION {
            return Err(Error::Verification);
        }
        let mut c = self.0.acquire().await.map_err(|_| Error::Unavailable)?;
        let actual = spaces::by_operation(&mut c, &op.id)
            .await
            .map_err(|_| Error::Unavailable)?;
        match actual {
            None if v.outcome == Outcome::Abort => Ok(()),
            Some(space)
                if v.outcome == Outcome::Commit
                    && space.created.actor_id == op.principal
                    && op.allocated_ids == [space.id.clone()] =>
            {
                let expected = result(&space)?;
                let decode = |body: &str| {
                    dto::OperationResult::from_json(body).map_err(|_| Error::Verification)
                };
                if decode(v.result_body.ok_or(Error::Verification)?)? != decode(&expected.body)?
                    || v.result_identity != Some(&expected.identity)
                {
                    return Err(Error::Verification);
                }
                Ok(())
            }
            _ => Err(Error::Verification),
        }
    }
}
struct CreateSpace {
    request: OperationRequest,
    code: String,
    description: Option<String>,
    store: ControlStore,
    epoch: i64,
}
impl CreateSpace {
    async fn check(&self, c: &mut sqlx::PgConnection) -> Result<(), Error> {
        if !self
            .store
            .standalone_admission(self.epoch)
            .await
            .map_err(|_| Error::Unavailable)?
        {
            return Err(Error::StaleOwner);
        }
        if !spaces::authorized(c, &self.request.principal)
            .await
            .map_err(|_| Error::Unavailable)?
        {
            return Err(Error::Business("permission_denied".into()));
        }
        Ok(())
    }
}
impl Mutation for CreateSpace {
    fn databases(&self) -> Vec<String> {
        vec![RESOURCE.into()]
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, Error> {
        let c = v.connection(RESOURCE)?;
        self.check(c).await?;
        if !spaces::list(c, &self.request.principal, Some(&self.code), None, 1)
            .await
            .map_err(|_| Error::Unavailable)?
            .is_empty()
        {
            return Err(Error::Conflict);
        }
        Ok(MutationPlan {
            allocated_ids: vec![self.code.clone()],
            targets: vec![format!("space:{}", self.code)],
            publication_scopes: vec![COLLECTION.into()],
            storage: Default::default(),
            storage_trees: Default::default(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, Error> {
        let op = w.operation_id().to_owned();
        let c = w.connection(RESOURCE)?;
        self.check(c).await?;
        let space = spaces::create(
            c,
            &self.request.principal,
            &op,
            &self.code,
            self.description.as_deref(),
        )
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(|e| e.is_unique_violation())
            {
                Error::Conflict
            } else {
                Error::Unavailable
            }
        })?;
        result(&space)
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), Error> {
        self.check(w.connection(RESOURCE)?).await
    }
}
pub struct Dispatcher {
    pub coordinator: Coordinator,
    pub verifier: SpaceVerifier,
    pub publication: Publication,
    pub store: ControlStore,
    pub kinds: [String; 1],
}
impl JobDispatcher for Dispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        let outcome = if let Some(id) = claim.operation_id() {
            self.coordinator.resume_decided(id, &self.verifier).await
        } else {
            let request = claim.request().map_err(|_| WorkerError::Protocol)?.clone();
            let Some((code, description)) = spaces::validate(&request.identity.payload) else {
                return Ok(DispatchOutcome::Rejected("invalid_request".into()));
            };
            if request.identity.target != COLLECTION
                || request.identity.operation_id != "create_entity"
                || !request.identity.preconditions.is_empty()
            {
                return Ok(DispatchOutcome::Rejected("invalid_request".into()));
            }
            let mutation = CreateSpace {
                store: self.store.clone(),
                epoch: claim.epoch(),
                request,
                code,
                description,
            };
            self.coordinator
                .execute_job(&claim, mutation, &self.verifier)
                .await
        };
        match outcome {
            Ok(Execution::Resolved(proof)) => {
                self.publication
                    .publish(proof)
                    .await
                    .map_err(|_| WorkerError::QueueUnavailable)?;
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(r)) if r.state.terminal() => Ok(DispatchOutcome::Completed),
            Ok(_) => Ok(DispatchOutcome::Recovering),
            Err(Error::Business(code)) => Ok(DispatchOutcome::Rejected(code)),
            Err(Error::Invalid) => Ok(DispatchOutcome::Rejected("invalid_request".into())),
            Err(Error::Conflict) => Ok(DispatchOutcome::Rejected("conflict".into())),
            Err(_) => Err(WorkerError::QueueUnavailable),
        }
    }
}
