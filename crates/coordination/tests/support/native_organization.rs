use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::{
        MutationError, NativeMutationRules, OrganizationCommand, OrganizationWriter,
        PlannedOrganization,
    },
    records::{ReadSettings, RecordKind, RecordReader},
};
use openmis_coordination::{
    coordinator::{
        CommitResult, CoordinatorError, Mutation, MutationPlan, ResultVerifier, Validation,
        Verification, WriteSet,
    },
    operation::{OperationRequest, Outcome, RequestIdentity},
    publication::Publication,
};
use serde_json::json;
use sqlx::{
    ConnectOptions, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeMap, time::Duration};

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
pub fn reader(pool: &PgPool, publication: &Publication) -> RecordReader<Publication> {
    RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        publication.clone(),
        ReadSettings {
            max_page_size: 256,
            max_scan: 1024,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(3),
        },
    )
    .unwrap()
}
pub fn writer(pool: &PgPool, publication: &Publication) -> OrganizationWriter<Publication> {
    OrganizationWriter::new(
        AccessDirectory::new(pool.clone(), true),
        reader(pool, publication),
    )
    .with_native_rules(NativeMutationRules::from_native_settings(
        Some(true),
        Some(".*"),
    ))
}
pub(super) fn failure(error: MutationError) -> CoordinatorError {
    match error {
        MutationError::Busy => CoordinatorError::Busy,
        MutationError::Conflict => CoordinatorError::Conflict,
        MutationError::Precondition => CoordinatorError::Precondition,
        MutationError::Unavailable => CoordinatorError::Unavailable,
        _ => CoordinatorError::Business("native_rejected".into()),
    }
}
pub struct Adapter {
    pool: PgPool,
    publication: Publication,
    writer: OrganizationWriter<Publication>,
    access: AccessDirectory,
    actor: String,
    command: Option<OrganizationCommand>,
    plan: Option<PlannedOrganization>,
    pub expire_before_prepare: bool,
}
impl Adapter {
    pub fn new(
        pool: &PgPool,
        publication: &Publication,
        actor: &str,
        command: OrganizationCommand,
    ) -> Self {
        Self {
            pool: pool.clone(),
            publication: publication.clone(),
            writer: writer(pool, publication),
            access: AccessDirectory::new(pool.clone(), true),
            actor: actor.into(),
            command: Some(command),
            plan: None,
            expire_before_prepare: false,
        }
    }
}
impl Mutation for Adapter {
    fn databases(&self) -> Vec<String> {
        vec!["native-main".into()]
    }
    async fn validate(
        &mut self,
        validation: &mut Validation,
    ) -> Result<MutationPlan, CoordinatorError> {
        let plan = self
            .writer
            .validate_in(
                validation.connection("native-main")?,
                &self.actor,
                self.command.take().ok_or(CoordinatorError::Invalid)?,
            )
            .await
            .map_err(failure)?;
        let result = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets: vec![plan.id().into()],
            storage_trees: Default::default(),
            publication_scopes: plan.publication_scopes().to_vec(),
            storage: BTreeMap::new(),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply_in(writes.connection("native-main")?)
            .await
            .map_err(failure)?;
        let reader = RecordReader::new(
            self.pool.clone(),
            self.access.clone(),
            writes.receipt_barrier(&self.publication),
            ReadSettings {
                max_page_size: 200,
                max_scan: 1024,
                max_native_bytes: 8_388_608,
                deadline: Duration::from_secs(3),
            },
        )
        .map_err(|_| CoordinatorError::Verification)?;
        let record = reader
            .transaction_record(
                writes.connection("native-main")?,
                &self.actor,
                plan.kind(),
                plan.id(),
            )
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        let identity =
            json!({"kind":plan.kind().name(),"id":plan.id(),"revision":record.revision()});
        Ok(CommitResult {
            body: identity.to_string(),
            identity,
        })
    }
    async fn before_prepare(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.expire_before_prepare {
            sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1")
                .bind(&self.actor).execute(writes.connection("native-main")?).await.map_err(|_|CoordinatorError::Unavailable)?;
        }
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(writes.connection("native-main")?, &self.access)
            .await
            .map_err(failure)
    }
}
pub struct Verifier {
    pub pool: PgPool,
    pub code: String,
    pub kind: RecordKind,
    pub description: Option<String>,
    pub actor: String,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let sql = match self.kind {
            RecordKind::Spaces => {
                "SELECT code AS identity,description,pers_id_registerer::text AS actor FROM spaces WHERE code=$1"
            }
            RecordKind::Projects => {
                "SELECT perm_id AS identity,description,pers_id_modifier::text AS actor FROM projects WHERE code=$1"
            }
            _ => return Err(CoordinatorError::Invalid),
        };
        let row = sqlx::query(sql)
            .bind(&self.code)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        if v.outcome == Outcome::Abort {
            return if row.is_none() {
                Ok(())
            } else {
                Err(CoordinatorError::Verification)
            };
        }
        let row = row.ok_or(CoordinatorError::Verification)?;
        if v.result_identity.and_then(|i| i["id"].as_str()) != Some(row.get::<&str, _>("identity"))
            || row.get::<Option<String>, _>("description") != self.description
            || row.get::<String, _>("actor") != self.actor
        {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
pub fn request(actor: &str, key: &str, command: &OrganizationCommand) -> OperationRequest {
    OperationRequest {
        principal: actor.into(),
        idempotency_key: key.into(),
        identity: RequestIdentity {
            operation_id: "native_organization_fixture".into(),
            target: key.into(),
            payload: json!({"command":format!("{command:?}")}),
            preconditions: BTreeMap::new(),
        },
    }
}
