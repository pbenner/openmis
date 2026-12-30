//! Trusted worker orchestration. API replicas enqueue typed intent; they never
//! receive this native-transaction or filesystem capability.
pub(crate) mod execution;
use crate::{
    control::ControlStore,
    decision::DecisionError,
    operation::{self, OperationError, OperationLimits, OperationRecord, Outcome},
    participant::{ParticipantError, PgInventory, PgValidationTransaction, PgWriteTransaction},
    storage_participant::{StorageChange, StorageError, StorageInventory},
};
use serde_json::Value;
use std::{collections::BTreeMap, fmt, future::Future, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoordinatorError {
    Invalid,
    Unavailable,
    Conflict,
    Precondition,
    Busy,
    StaleOwner,
    Verification,
    Interrupted,
    UnknownOutcome,
    Business(String),
}
impl fmt::Display for CoordinatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if matches!(self, Self::Business(_)) {
            write!(f, "Coordinator: business rule rejected")
        } else {
            write!(f, "Coordinator: {self:?}")
        }
    }
}
impl std::error::Error for CoordinatorError {}
impl From<OperationError> for CoordinatorError {
    fn from(e: OperationError) -> Self {
        match e {
            OperationError::Invalid => Self::Invalid,
            OperationError::PreconditionFailed => Self::Precondition,
            OperationError::Conflict => Self::Conflict,
            OperationError::Capacity => Self::Busy,
            OperationError::StaleOwner => Self::StaleOwner,
            _ => Self::Unavailable,
        }
    }
}
impl From<ParticipantError> for CoordinatorError {
    fn from(e: ParticipantError) -> Self {
        match e {
            ParticipantError::Invalid
            | ParticipantError::WrongIdentity
            | ParticipantError::UnsafePrincipal => Self::Invalid,
            ParticipantError::Conflict => Self::Conflict,
            ParticipantError::Capacity => Self::Busy,
            ParticipantError::StaleOwner => Self::StaleOwner,
            ParticipantError::UnknownOutcome | ParticipantError::IntegrityIncident => {
                Self::UnknownOutcome
            }
            _ => Self::Unavailable,
        }
    }
}
impl From<StorageError> for CoordinatorError {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Invalid | StorageError::UnsafePath | StorageError::UnsupportedLayout => {
                Self::Invalid
            }
            StorageError::Conflict => Self::Conflict,
            StorageError::Capacity | StorageError::Busy => Self::Busy,
            StorageError::StaleOwner => Self::StaleOwner,
            StorageError::IntegrityIncident => Self::UnknownOutcome,
            StorageError::Interrupted => Self::Interrupted,
            _ => Self::Unavailable,
        }
    }
}
impl From<DecisionError> for CoordinatorError {
    fn from(e: DecisionError) -> Self {
        match e {
            DecisionError::Invalid => Self::Invalid,
            DecisionError::Conflict | DecisionError::NotPrepared => Self::Conflict,
            DecisionError::StaleOwner => Self::StaleOwner,
            _ => Self::Unavailable,
        }
    }
}
impl CoordinatorError {
    fn admission(self) -> OperationError {
        match self {
            Self::Invalid => OperationError::Invalid,
            Self::Conflict => OperationError::Conflict,
            Self::Precondition | Self::Business(_) => OperationError::PreconditionFailed,
            Self::Busy => OperationError::Capacity,
            Self::StaleOwner => OperationError::StaleOwner,
            _ => OperationError::Unavailable,
        }
    }
    fn code(&self) -> String {
        if let Self::Business(code) = self
            && !code.is_empty()
            && code.len() <= 128
            && code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            code.clone()
        } else {
            "mutation_failed".into()
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct CoordinatorLimits {
    pub operations: OperationLimits,
    pub max_active: usize,
    pub max_result_bytes: u32,
}
pub struct MutationPlan {
    pub allocated_ids: Vec<String>,
    pub targets: Vec<String>,
    /// Query domains affected by this change, including searches/lists, history
    /// and relationship views. Direct target scopes are added automatically.
    pub publication_scopes: Vec<String>,
    pub storage: BTreeMap<String, Vec<StorageChange>>,
    /// Complete inventories for resources requiring ordered overlapping effects.
    /// Keys must be a subset of storage; omitted resources use disjoint effects.
    pub storage_trees: BTreeMap<String, Vec<crate::storage_participant::StorageTree>>,
}
pub struct CommitResult {
    pub body: String,
    pub identity: Value,
}
/// Implemented only by versioned, authorized application services. Validation may
/// lock/read native rows but must not mutate them; apply runs after durable intent.
pub trait Mutation: Send {
    fn databases(&self) -> Vec<String>;
    /// Validated adapter-specific scope, retained independently of result data.
    /// It is captured after validation and cannot be changed after admission.
    fn receipt_authorization(&self) -> Option<Value> {
        None
    }
    fn validate(
        &mut self,
        validation: &mut Validation,
    ) -> impl Future<Output = Result<MutationPlan, CoordinatorError>> + Send;
    fn apply(
        &mut self,
        writes: &mut WriteSet,
    ) -> impl Future<Output = Result<CommitResult, CoordinatorError>> + Send;
    /// Recheck current permissions, source approvals and invariants under the
    /// retained native locks immediately before preparation becomes irreversible.
    fn before_prepare(
        &mut self,
        writes: &mut WriteSet,
    ) -> impl Future<Output = Result<(), CoordinatorError>> + Send;
}
pub struct Validation {
    transactions: BTreeMap<String, PgValidationTransaction>,
}
impl Validation {
    pub fn connection(
        &mut self,
        resource: &str,
    ) -> Result<&mut sqlx::PgConnection, CoordinatorError> {
        self.transactions
            .get_mut(resource)
            .map(PgValidationTransaction::connection)
            .ok_or(CoordinatorError::Invalid)
    }
}
pub struct WriteSet {
    operation_id: String,
    epoch: i64,
    transactions: BTreeMap<String, PgWriteTransaction>,
}
impl WriteSet {
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }
    pub fn epoch(&self) -> i64 {
        self.epoch
    }
    /// Forecasts the version released by this operation's eventual publication.
    /// It confers no public read permission and cannot bypass another operation.
    pub fn receipt_barrier(
        &self,
        publication: &crate::publication::Publication,
    ) -> crate::publication::ReceiptPublication {
        crate::publication::ReceiptPublication::new(
            publication.clone(),
            self.operation_id.clone(),
            self.epoch,
        )
    }
    pub fn connection(
        &mut self,
        resource: &str,
    ) -> Result<&mut sqlx::PgConnection, CoordinatorError> {
        self.transactions
            .get_mut(resource)
            .map(PgWriteTransaction::connection)
            .ok_or(CoordinatorError::Invalid)
    }
    async fn rollback(self) -> Result<(), CoordinatorError> {
        let mut failure = None;
        for (_, tx) in self.transactions {
            if let Err(error) = tx.rollback().await {
                failure = Some(error);
            }
        }
        failure.map_or(Ok(()), |e| Err(e.into()))
    }
}
pub struct Verification<'a> {
    pub operation: &'a OperationRecord,
    pub outcome: Outcome,
    pub result_body: Option<&'a str>,
    pub result_identity: Option<&'a Value>,
}
/// Read-only, domain-specific checks of the persisted result. Recovery uses this
/// interface without recreating or reexecuting the original Mutation.
pub trait ResultVerifier: Send + Sync {
    fn verify(
        &self,
        verification: &Verification<'_>,
    ) -> impl Future<Output = Result<(), CoordinatorError>> + Send;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoordinatorPoint {
    IntentDurable,
    BeforeParticipantPrepare,
    ParticipantPrepared,
    BeforeDecision,
    DecisionCommitted,
    ParticipantResolved,
    AllParticipantsResolved,
}
pub struct CoordinatorEvent<'a> {
    pub operation_id: &'a str,
    pub point: CoordinatorPoint,
    pub resource: Option<&'a str>,
}
pub trait CoordinatorObserver: Send + Sync {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError>;
}
/// All participants and native result checks passed. This is intentionally not an
/// operation-success receipt; T028's publisher must still release read barriers.
pub struct ResolvedOperation {
    pub(crate) id: String,
    pub(crate) epoch: i64,
    pub(crate) outcome: Outcome,
}
impl ResolvedOperation {
    pub fn operation_id(&self) -> &str {
        &self.id
    }
    pub fn outcome(&self) -> Outcome {
        self.outcome
    }
    pub fn epoch(&self) -> i64 {
        self.epoch
    }
}
pub enum Execution {
    Replay(Box<OperationRecord>),
    Resolved(ResolvedOperation),
    Pending {
        operation_id: String,
        error: CoordinatorError,
    },
}
pub struct Coordinator {
    store: ControlStore,
    epoch: i64,
    postgres: PgInventory,
    storage: StorageInventory,
    limits: CoordinatorLimits,
    budget: Arc<tokio::sync::Semaphore>,
    observer: Option<Arc<dyn CoordinatorObserver>>,
}
impl Coordinator {
    pub async fn open(
        store: ControlStore,
        epoch: i64,
        postgres: PgInventory,
        storage: StorageInventory,
        limits: CoordinatorLimits,
        observer: Option<Arc<dyn CoordinatorObserver>>,
    ) -> Result<Self, CoordinatorError> {
        if !(1..=64).contains(&limits.max_active)
            || !(1..=2_147_483_648).contains(&limits.max_result_bytes)
            || !storage.matches_epoch(epoch)
        {
            return Err(CoordinatorError::Invalid);
        }
        let mut connection = store
            .pool
            .acquire()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        operation::owner(&mut connection, epoch, false).await?;
        let manifest: Value = sqlx::query_scalar(
            "SELECT release_manifest FROM openmis_control.installation WHERE singleton",
        )
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
        if let Some(databases) = manifest.get("database_versions").and_then(Value::as_object) {
            if databases
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>()
                != postgres.database_names()
            {
                return Err(CoordinatorError::Invalid);
            }
        } else if manifest.get("control_only_test") != Some(&Value::Bool(true)) {
            return Err(CoordinatorError::Invalid);
        }
        drop(connection);
        Ok(Self {
            store,
            epoch,
            postgres,
            storage,
            limits,
            budget: Arc::new(tokio::sync::Semaphore::new(limits.max_active)),
            observer,
        })
    }
    fn observe(
        &self,
        id: &str,
        point: CoordinatorPoint,
        resource: Option<&str>,
    ) -> Result<(), CoordinatorError> {
        self.observer.as_ref().map_or(Ok(()), |o| {
            o.reached(&CoordinatorEvent {
                operation_id: id,
                point,
                resource,
            })
        })
    }
}
