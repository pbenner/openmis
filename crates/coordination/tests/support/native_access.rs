use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    access_mutations::{AccessCommand, AccessRecord, AccessWriter, PlannedAccess, get_in},
    mutations::MutationError,
};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
};
use serde_json::json;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::collections::BTreeMap;

pub async fn pool(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(
            url.parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
fn failure(error: MutationError) -> CoordinatorError {
    match error {
        MutationError::Busy => CoordinatorError::Busy,
        MutationError::Conflict => CoordinatorError::Conflict,
        MutationError::Precondition => CoordinatorError::Precondition,
        MutationError::Unavailable => CoordinatorError::Unavailable,
        _ => CoordinatorError::Business("native_rejected".into()),
    }
}
struct Adapter {
    directory: AccessDirectory,
    actor: String,
    command: Option<AccessCommand>,
    plan: Option<PlannedAccess>,
}
impl Mutation for Adapter {
    fn databases(&self) -> Vec<String> {
        vec!["native-main".into()]
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let plan = AccessWriter::new(self.directory.clone())
            .validate_in(
                v.connection("native-main")?,
                &self.actor,
                self.command.take().ok_or(CoordinatorError::Invalid)?,
            )
            .await
            .map_err(failure)?;
        let result = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets: vec![format!("{}:{}", plan.kind().name(), plan.id())],
            storage_trees: Default::default(),
            publication_scopes: plan.publication_scopes().to_vec(),
            storage: BTreeMap::new(),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply_in(w.connection("native-main")?)
            .await
            .map_err(failure)?;
        let body = json!({"kind":plan.kind().name(),"id":plan.id(),"record":plan.record()});
        Ok(CommitResult {
            body: body.to_string(),
            identity: json!({"kind":plan.kind().name(),"id":plan.id()}),
        })
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(w.connection("native-main")?, &self.directory)
            .await
            .map_err(failure)
    }
}
struct Verifier(PgPool);
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.outcome == Outcome::Abort {
            return Ok(());
        }
        let body: serde_json::Value =
            serde_json::from_str(v.result_body.ok_or(CoordinatorError::Verification)?)
                .map_err(|_| CoordinatorError::Verification)?;
        let kind = serde_json::from_value(body["kind"].clone())
            .map_err(|_| CoordinatorError::Verification)?;
        let id = body["id"].as_str().ok_or(CoordinatorError::Verification)?;
        let mut tx = self
            .0
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let actual = get_in(&mut tx, kind, id).await.map_err(failure)?;
        if serde_json::to_value(actual).map_err(|_| CoordinatorError::Verification)?
            != body["record"]
        {
            return Err(CoordinatorError::Verification);
        }
        tx.commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        Ok(())
    }
}
pub struct Runner<'a> {
    pub coordinator: &'a Coordinator,
    pub publication: &'a Publication,
    pub pool: &'a PgPool,
    pub actor: &'a str,
    pub unique: u128,
}
impl Runner<'_> {
    async fn run(&self, label: &str, command: AccessCommand) -> Option<AccessRecord> {
        let input = OperationRequest {
            principal: self.actor.into(),
            idempotency_key: format!("access-{}-{label}", self.unique),
            identity: RequestIdentity {
                operation_id: "native_access_fixture".into(),
                target: label.into(),
                payload: json!({"command":format!("{command:?}")}),
                preconditions: BTreeMap::new(),
            },
        };
        let adapter = || Adapter {
            directory: AccessDirectory::new(self.pool.clone(), true),
            actor: self.actor.into(),
            command: Some(command.clone()),
            plan: None,
        };
        let Execution::Resolved(proof) = self
            .coordinator
            .execute(input.clone(), adapter(), &Verifier(self.pool.clone()))
            .await
            .unwrap()
        else {
            panic!("Access write must resolve");
        };
        let completed = self.publication.publish(proof).await.unwrap();
        assert_eq!(completed.state, OperationState::Completed);
        let Execution::Replay(replay) = self
            .coordinator
            .execute(input, adapter(), &Verifier(self.pool.clone()))
            .await
            .unwrap()
        else {
            panic!("Access mutation must replay");
        };
        assert_eq!(replay.id, completed.id);
        let body: serde_json::Value =
            serde_json::from_str(completed.result_body.as_ref().unwrap()).unwrap();
        serde_json::from_value(body["record"].clone()).unwrap()
    }
    pub async fn execute(&self, label: &str, command: AccessCommand) -> AccessRecord {
        self.run(label, command).await.unwrap()
    }
    pub async fn delete(&self, label: &str, record: AccessRecord) {
        assert!(
            self.run(
                label,
                AccessCommand::Delete {
                    kind: record.kind,
                    id: record.id,
                    expected_revision: record.revision
                }
            )
            .await
            .is_none()
        );
    }
}
