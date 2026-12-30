//! Atomic control-database actions and permanent receipts, independent of native
//! write admission. No participant credential or host command enters this API.
mod actions;
pub(crate) mod reads;
use crate::{
    control::ControlStore,
    handover::{self, EvidenceNote, HandoverRequest},
    operation::{self, Admission, OperationError, OperationRequest},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row};

pub enum ManagementAction {
    ModelPreview(Box<openmis_domain::metadata::preview_record::PreviewInput>),
    Proposal(Box<crate::proposals::ProposalCommand>),
    Process(Box<crate::processes::ProcessCommand>),
    Assessment {
        profile_id: String,
        document: Value,
    },
    CreateHandover(HandoverRequest),
    Note {
        id: String,
        revision: i64,
        notes: Vec<EvidenceNote>,
    },
    Advance {
        id: String,
        revision: i64,
    },
    Abort {
        id: String,
        revision: i64,
        reason: String,
    },
}
impl ManagementAction {
    fn name(&self) -> &'static str {
        match self {
            Self::ModelPreview(_) => "preview_model",
            Self::Proposal(command) => command.operation(),
            Self::Process(command) => command.operation(),
            Self::Assessment { .. } => "create_compatibility_assessment",
            Self::CreateHandover(_) => "create_handover",
            _ => "update_handover",
        }
    }
    fn maximum_bytes(&self) -> u32 {
        if matches!(self, Self::Proposal(_)) {
            72 * 1024 * 1024
        } else if matches!(self, Self::ModelPreview(_)) {
            64 * 1024 * 1024
        } else {
            4_194_304
        }
    }
}
pub enum ManagementEffect {
    ModelPreview(Box<openmis_domain::metadata::preview_record::ModelPreview>),
    Proposal(Box<openmis_domain::proposal::Proposal>),
    Process(openmis_domain::process::ProcessDefinition),
    Assessment(Value),
    Handover {
        record: handover::Handover,
        updated_at: String,
        advance_requested: bool,
    },
}
pub struct ManagementResult {
    pub body: String,
    pub identity: Value,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementError {
    Invalid,
    Unavailable,
    Conflict,
    Precondition,
    NotFound,
    Capacity,
}
impl std::fmt::Display for ManagementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Management: {self:?}")
    }
}
impl std::error::Error for ManagementError {}
impl From<OperationError> for ManagementError {
    fn from(e: OperationError) -> Self {
        match e {
            OperationError::Invalid => Self::Invalid,
            OperationError::Conflict => Self::Conflict,
            OperationError::PreconditionFailed => Self::Precondition,
            OperationError::Capacity => Self::Capacity,
            _ => Self::Unavailable,
        }
    }
}
impl From<handover::HandoverError> for ManagementError {
    fn from(e: handover::HandoverError) -> Self {
        use handover::HandoverError::*;
        match e {
            Invalid => Self::Invalid,
            Unavailable => Self::Unavailable,
            NotFound => Self::NotFound,
            Conflict | StaleOwner | Busy | Unsettled | Incomplete | WrongIdentity => Self::Conflict,
        }
    }
}
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}

impl ControlStore {
    /// Lookup runs before profile collection and stale resource preconditions.
    /// Current authorization is the application's responsibility on every replay.
    pub async fn management_replay(
        &self,
        request: &OperationRequest,
    ) -> Result<Option<operation::OperationRecord>, ManagementError> {
        let (_, digest) = operation::encode(request)?;
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        Ok(operation::lookup(&mut connection, request, &digest).await?)
    }
    pub async fn latest_compatibility_report(&self) -> Result<Option<String>, ManagementError> {
        sqlx::query_scalar("SELECT document FROM openmis_control.compatibility_report WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) ORDER BY created_at DESC,id DESC LIMIT 1")
            .fetch_optional(&self.pool).await.map_err(unavailable)
    }
    pub async fn management_handover(&self, id: &str) -> Result<ManagementEffect, ManagementError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        actions::handover_view(&mut connection, id).await
    }
    /// The callback only serializes a typed public result. Its failure rolls back
    /// the action; COMMIT persists the action, immutable decision and receipt together.
    pub async fn execute_management<F>(
        &self,
        request: OperationRequest,
        action: ManagementAction,
        max_request_bytes: u32,
        represent: F,
    ) -> Result<Admission, ManagementError>
    where
        F: FnOnce(ManagementEffect) -> Result<ManagementResult, ManagementError>,
    {
        let maximum_bytes = action.maximum_bytes();
        if matches!(&action, ManagementAction::ModelPreview(input) if input.actor!=request.principal)
            || matches!(&action, ManagementAction::Proposal(command) if command.actor()!=request.principal)
            || matches!(&action, ManagementAction::Process(command) if command.actor()!=request.principal)
            || request.identity.operation_id != action.name()
            || !(1..=maximum_bytes).contains(&max_request_bytes)
        {
            return Err(ManagementError::Invalid);
        }
        let (body, digest) = operation::encode(&request)?;
        if body.len() > max_request_bytes as usize {
            return Err(ManagementError::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query("SET LOCAL lock_timeout='5s'")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(
                serde_json::to_string(&(&request.principal, &request.idempotency_key))
                    .map_err(|_| ManagementError::Invalid)?,
            )
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        if let Some(operation) = operation::lookup(&mut tx, &request, &digest).await? {
            return Ok(Admission {
                operation,
                replayed: true,
            });
        }
        let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE principal=$1 AND idempotency_key=$2)").bind(&request.principal).bind(&request.idempotency_key).fetch_one(&mut *tx).await.map_err(unavailable)?;
        if reserved {
            return Err(ManagementError::Conflict);
        }
        let installation = sqlx::query(
            "SELECT id,epoch FROM openmis_control.installation WHERE singleton FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(unavailable)?;
        let effect = actions::apply(&mut tx, action).await?;
        let result = represent(effect)?;
        if result.body.len() > maximum_bytes as usize {
            return Err(ManagementError::Capacity);
        }
        let id:String=sqlx::query_scalar("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,participants_declared,control_only) VALUES(gen_random_uuid()::text,$1,$2,$3,$4,$5,$6,$7,'[]',$8,$9,'accepted',true,true) RETURNING id")
            .bind(installation.get::<String,_>("id")).bind(&request.principal).bind(&request.idempotency_key).bind(digest).bind(body).bind(&request.identity.operation_id).bind(&request.identity.target).bind(json!([request.identity.target])).bind(installation.get::<i64,_>("epoch")).fetch_one(&mut *tx).await.map_err(unavailable)?;
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity) VALUES($1,'commit',$2,$3,$4)")
            .bind(&id).bind(installation.get::<i64,_>("epoch")).bind(Sha256::digest(result.body.as_bytes()).to_vec()).bind(&result.identity).execute(&mut *tx).await.map_err(unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1")
            .bind(&id).bind(result.body).bind(result.identity).execute(&mut *tx).await.map_err(unavailable)?;
        let operation = operation::load(&mut tx, &id)
            .await?
            .ok_or(ManagementError::Unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(Admission {
            operation,
            replayed: false,
        })
    }
}

impl ControlStore {
    /// A Boolean permission check cannot expose unpublished canonical contents.
    /// Block it while access changes are unpublished and reject epoch/version races.
    pub async fn authorize_management<F, Fut>(&self, check: F) -> Result<bool, ManagementError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<bool, ManagementError>>,
    {
        self.authorize_access(None, check).await
    }
    /// Boolean-only receipt authorization may cross its own access barrier. The
    /// registered target policy still enforces pending/result publication rules.
    pub async fn authorize_receipt_access<F, Fut>(
        &self,
        id: &str,
        check: F,
    ) -> Result<bool, ManagementError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<bool, ManagementError>>,
    {
        if id.is_empty() || id.len() > 128 {
            return Err(ManagementError::Invalid);
        }
        self.authorize_access(Some(id), check).await
    }
    async fn authorize_access<F, Fut>(
        &self,
        own: Option<&str>,
        check: F,
    ) -> Result<bool, ManagementError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<bool, ManagementError>>,
    {
        let before = self.management_access_snapshot(own).await?;
        let result = check().await?;
        if self.management_access_snapshot(own).await? != before {
            return Err(ManagementError::Unavailable);
        }
        Ok(result)
    }
    async fn management_access_snapshot(
        &self,
        own: Option<&str>,
    ) -> Result<(i64, i64), ManagementError> {
        sqlx::query_as("SELECT i.epoch,coalesce((SELECT version FROM openmis_control.publication_version WHERE resource='native:access'),0) FROM openmis_control.installation i WHERE singleton AND NOT EXISTS(SELECT 1 FROM openmis_control.publication_barrier WHERE resource='native:access' AND ($1::text IS NULL OR operation_id<>$1))")
            .bind(own)
            .fetch_optional(&self.pool).await.map_err(unavailable)?.ok_or(ManagementError::Unavailable)
    }
}
