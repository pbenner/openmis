//! Durable request identity and receipt storage. This module never executes native
//! mutations. Callers hold canonical resource locks while validating fresh intent;
//! retries resolve the existing identity before those stale preconditions are checked.
use crate::control::ControlStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    future::Future,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationError {
    Invalid,
    Unavailable,
    Conflict,
    PreconditionFailed,
    Capacity,
    StaleOwner,
    IllegalTransition,
    DecisionRequired,
    PublicationRequired,
}
impl fmt::Display for OperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Operation store: {self:?}")
    }
}
impl std::error::Error for OperationError {}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestIdentity {
    pub operation_id: String,
    pub target: String,
    pub payload: Value,
    pub preconditions: BTreeMap<String, String>,
}
#[derive(Clone)]
pub struct OperationRequest {
    pub principal: String,
    pub idempotency_key: String,
    pub identity: RequestIdentity,
}
#[derive(Debug, Clone)]
pub struct AdmissionEvidence {
    pub participants: Vec<crate::participant::ParticipantAdmission>,
    pub allocated_ids: Vec<String>,
    pub targets: Vec<String>,
}
#[derive(Debug, Clone, Copy)]
pub struct OperationLimits {
    pub max_pending: u32,
    pub max_request_bytes: u32,
    pub max_targets: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Accepted,
    Preparing,
    Prepared,
    CommitDecided,
    Committing,
    Completed,
    AbortDecided,
    Aborting,
    Failed,
    Cancelled,
    Recovering,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Commit,
    Abort,
}
impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Abort => "abort",
        }
    }
}
impl OperationState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Preparing => "preparing",
            Self::Prepared => "prepared",
            Self::CommitDecided => "commit_decided",
            Self::Committing => "committing",
            Self::Completed => "completed",
            Self::AbortDecided => "abort_decided",
            Self::Aborting => "aborting",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Recovering => "recovering",
        }
    }
    pub fn terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
    pub fn allows(self, next: Self) -> bool {
        use OperationState::*;
        matches!(
            (self, next),
            (Accepted, Preparing | AbortDecided | Recovering)
                | (Preparing, Prepared | AbortDecided | Recovering)
                | (Prepared, CommitDecided | AbortDecided | Recovering)
                | (CommitDecided, Committing | Recovering)
                | (Committing, Completed | Recovering)
                | (AbortDecided, Aborting | Recovering)
                | (Aborting, Failed | Cancelled | Recovering)
                | (Recovering, CommitDecided | AbortDecided)
        )
    }
    fn required_decision(self) -> Option<Outcome> {
        match self {
            Self::CommitDecided | Self::Committing | Self::Completed => Some(Outcome::Commit),
            Self::AbortDecided | Self::Aborting | Self::Failed | Self::Cancelled => {
                Some(Outcome::Abort)
            }
            _ => None,
        }
    }
}
/// Only the coordination crate's durable decision writer can construct this permit.
/// T024 supplies that writer; HTTP callers cannot assert that a decision was recorded.
pub struct DecisionPermit {
    pub(crate) operation_id: String,
    pub(crate) epoch: i64,
    pub(crate) outcome: Outcome,
    pub(crate) result_body: Option<String>,
    pub(crate) result_identity: Option<Value>,
    pub(crate) error_code: Option<String>,
}
/// Produced by verified participant/publication resolution, never from request data.
pub struct PublicationPermit {
    pub(crate) operation_id: String,
    pub(crate) epoch: i64,
}

pub struct OperationRecord {
    pub(crate) coordinated: bool,
    pub(crate) publication_scopes: Vec<String>,
    pub id: String,
    pub principal: String,
    pub operation_id: String,
    pub target: String,
    pub request_body: Option<String>,
    pub allocated_ids: Vec<String>,
    pub targets: Vec<String>,
    pub owner_epoch: i64,
    pub receipt_authorization: Option<Value>,
    pub state: OperationState,
    pub revision: i64,
    pub decision: Option<Outcome>,
    pub result_body: Option<String>,
    pub result_identity: Option<Value>,
    pub result_pruned: bool,
    pub cancel_requested: bool,
    pub error_code: Option<String>,
    pub validation_fields: Vec<crate::process_submission::ValidationField>,
    pub accepted_at: i64,
    pub updated_at: i64,
}
impl fmt::Debug for OperationRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationRecord")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("revision", &self.revision)
            .field("payloads", &"[REDACTED]")
            .finish()
    }
}
#[derive(Debug)]
pub struct Admission {
    pub operation: OperationRecord,
    pub replayed: bool,
}
fn bounded(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && !text.contains('\0')
}
pub(crate) fn encode(request: &OperationRequest) -> Result<(String, Vec<u8>), OperationError> {
    if !bounded(&request.principal, 512)
        || !(16..=128).contains(&request.idempotency_key.len())
        || request.idempotency_key.contains('\0')
        || !bounded(&request.identity.operation_id, 128)
        || !bounded(&request.identity.target, 512)
        || !request.identity.payload.is_object()
        || request
            .identity
            .preconditions
            .iter()
            .any(|(key, value)| !bounded(key, 512) || !bounded(value, 512))
    {
        return Err(OperationError::Invalid);
    }
    // Sort recursively even if another workspace dependency enables preserve_order.
    // Exact numbers and JSON-text properties retain their wire representation.
    let mut value = serde_json::to_value(&request.identity).map_err(|_| OperationError::Invalid)?;
    value.sort_all_objects();
    let body = serde_json::to_string(&value).map_err(|_| OperationError::Invalid)?;
    let digest = Sha256::digest(body.as_bytes()).to_vec();
    Ok((body, digest))
}
pub(crate) async fn load(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<OperationRecord>, OperationError> {
    let row=sqlx::query("SELECT *,coalesce((SELECT fields FROM openmis_control.operation_validation_error WHERE operation_id=openmis_control.operation.id),'[]'::jsonb) AS validation_fields,floor(extract(epoch FROM accepted_at))::bigint AS accepted_seconds,floor(extract(epoch FROM updated_at))::bigint AS updated_seconds FROM openmis_control.operation WHERE id=$1").bind(id).fetch_optional(connection).await.map_err(|_|OperationError::Unavailable)?;
    row.map(|row| {
        Ok(OperationRecord {
            coordinated: row.get("coordinated"),
            publication_scopes: serde_json::from_value(row.get("publication_scopes"))
                .map_err(|_| OperationError::Unavailable)?,
            id: row.get("id"),
            principal: row.get("principal"),
            operation_id: row.get("operation_id"),
            target: row.get("target"),
            request_body: row.get("request_body"),
            allocated_ids: serde_json::from_value(row.get("allocated_ids"))
                .map_err(|_| OperationError::Unavailable)?,
            targets: serde_json::from_value(row.get("targets"))
                .map_err(|_| OperationError::Unavailable)?,
            owner_epoch: row.get("owner_epoch"),
            receipt_authorization: row.get("receipt_authorization"),
            state: serde_json::from_value(Value::String(row.get("state")))
                .map_err(|_| OperationError::Unavailable)?,
            revision: row.get("revision"),
            decision: match row.get::<Option<String>, _>("decision").as_deref() {
                Some("commit") => Some(Outcome::Commit),
                Some("abort") => Some(Outcome::Abort),
                None => None,
                _ => return Err(OperationError::Unavailable),
            },
            result_body: row.get("result_body"),
            result_identity: row.get("result_identity"),
            result_pruned: row.get("result_pruned"),
            cancel_requested: row.get("cancel_requested"),
            error_code: row.get("error_code"),
            validation_fields: serde_json::from_value(row.get("validation_fields"))
                .map_err(|_| OperationError::Unavailable)?,
            accepted_at: row.get("accepted_seconds"),
            updated_at: row.get("updated_seconds"),
        })
    })
    .transpose()
}
pub(crate) async fn lookup(
    connection: &mut PgConnection,
    request: &OperationRequest,
    digest: &[u8],
) -> Result<Option<OperationRecord>, OperationError> {
    let row=sqlx::query("SELECT id,request_digest FROM openmis_control.operation WHERE principal=$1 AND idempotency_key=$2 AND installation_id=(SELECT id FROM openmis_control.installation WHERE singleton)")
        .bind(&request.principal).bind(&request.idempotency_key).fetch_optional(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.get::<Vec<u8>, _>("request_digest") != digest {
        return Err(OperationError::Conflict);
    }
    load(connection, &row.get::<String, _>("id")).await
}
pub(crate) async fn owner(
    connection: &mut PgConnection,
    epoch: i64,
    lock: bool,
) -> Result<(), OperationError> {
    if epoch <= 0 {
        return Err(OperationError::StaleOwner);
    }
    if lock {
        sqlx::query(
            "SELECT singleton FROM openmis_control.installation WHERE singleton FOR UPDATE",
        )
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| OperationError::Unavailable)?;
    }
    let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.installation i WHERE i.singleton AND i.active_family='openmis' AND i.mode='enabled' AND i.epoch=$1 AND NOT EXISTS(SELECT 1 FROM openmis_control.writer_fence pending WHERE pending.installation_id=i.id AND pending.old_epoch=i.epoch AND pending.verified_at IS NULL))").bind(epoch).fetch_one(connection).await.map_err(|_|OperationError::Unavailable)?;
    if allowed {
        Ok(())
    } else {
        Err(OperationError::StaleOwner)
    }
}

/// A verified fence permits resolution while admission remains blocked. It does
/// not authorize a new operation or preparation in the retired generation.
pub(crate) async fn resolution_owner(
    connection: &mut PgConnection,
    epoch: i64,
    lock: bool,
) -> Result<(), OperationError> {
    if epoch <= 0 {
        return Err(OperationError::StaleOwner);
    }
    if lock {
        sqlx::query(
            "SELECT singleton FROM openmis_control.installation WHERE singleton FOR UPDATE",
        )
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| OperationError::Unavailable)?;
    }
    let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.installation i WHERE i.singleton AND i.active_family='openmis' AND i.epoch=$1 AND NOT EXISTS(SELECT 1 FROM openmis_control.writer_fence pending WHERE pending.installation_id=i.id AND pending.old_epoch=i.epoch AND pending.verified_at IS NULL) AND (i.mode='enabled' OR (i.mode='blocked' AND EXISTS(SELECT 1 FROM openmis_control.writer_fence f WHERE f.installation_id=i.id AND f.new_epoch=i.epoch AND f.verified_at IS NOT NULL))))").bind(epoch).fetch_one(connection).await.map_err(|_|OperationError::Unavailable)?;
    if allowed {
        Ok(())
    } else {
        Err(OperationError::StaleOwner)
    }
}

impl ControlStore {
    /// Internal worker/controller lookup with mandatory principal scoping. The HTTP
    /// service additionally rechecks current native visibility before exposing results.
    pub async fn operation_for(
        &self,
        principal: &str,
        id: &str,
    ) -> Result<Option<OperationRecord>, OperationError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        let visible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM openmis_control.operation WHERE id=$1 AND principal=$2)",
        )
        .bind(id)
        .bind(principal)
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| OperationError::Unavailable)?;
        if !visible {
            return Ok(None);
        }
        load(&mut connection, id).await
    }
    pub async fn lookup_operation_request(
        &self,
        request: &OperationRequest,
    ) -> Result<Option<OperationRecord>, OperationError> {
        let (_, digest) = encode(request)?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        lookup(&mut connection, request, &digest).await
    }
    /// Validate only fresh intent. The callback must acquire and retain canonical
    /// resource locks through subsequent preparation. It must not commit business
    /// changes. A replay bypasses this callback, including after response pruning.
    pub async fn admit_operation<F, Fut>(
        &self,
        request: OperationRequest,
        epoch: i64,
        limits: OperationLimits,
        validate: F,
    ) -> Result<Admission, OperationError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<AdmissionEvidence, OperationError>>,
    {
        self.admit_inner(
            request,
            epoch,
            limits,
            || async { validate().await.map(|e| (e, Vec::new(), None)) },
            false,
            None,
        )
        .await
    }
    pub(crate) async fn admit_coordinated_operation<F, Fut>(
        &self,
        request: OperationRequest,
        epoch: i64,
        limits: OperationLimits,
        validate: F,
        job: Option<&crate::jobs::JobClaim>,
    ) -> Result<Admission, OperationError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<
            Output = Result<(AdmissionEvidence, Vec<String>, Option<Value>), OperationError>,
        >,
    {
        self.admit_inner(request, epoch, limits, validate, true, job)
            .await
    }
    async fn admit_inner<F, Fut>(
        &self,
        request: OperationRequest,
        epoch: i64,
        limits: OperationLimits,
        validate: F,
        coordinated: bool,
        job: Option<&crate::jobs::JobClaim>,
    ) -> Result<Admission, OperationError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<
            Output = Result<(AdmissionEvidence, Vec<String>, Option<Value>), OperationError>,
        >,
    {
        let (body, digest) = encode(&request)?;
        if !(1..=1_000_000).contains(&limits.max_pending)
            || !(1..=2_147_483_648).contains(&limits.max_request_bytes)
            || !(1..=65_536).contains(&limits.max_targets)
            || body.len() > limits.max_request_bytes as usize
        {
            return Err(OperationError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        // Per-key serialization keeps the global capacity lock out of potentially
        // blocking native precondition checks. Hash collisions only serialize work.
        let key = serde_json::to_string(&(&request.principal, &request.idempotency_key))
            .map_err(|_| OperationError::Invalid)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(|_| OperationError::Unavailable)?;
        if let Some(operation) = lookup(&mut tx, &request, &digest).await? {
            return Ok(Admission {
                operation,
                replayed: true,
            });
        }
        owner(&mut tx, epoch, false).await?;
        if let Some(claim) = job {
            crate::jobs::control::guard_admission(&mut tx, claim, &request, &digest).await?;
        }
        admission_open(&mut tx, job.is_some()).await?;
        let (mut evidence, mut scopes, receipt_authorization) = validate().await?;
        if receipt_authorization
            .as_ref()
            .is_some_and(|v| !v.is_object() || v.to_string().len() > 65536)
        {
            return Err(OperationError::Invalid);
        }
        evidence.targets.sort();
        evidence.targets.dedup();
        if evidence.targets.is_empty()
            || evidence.targets.len() > limits.max_targets as usize
            || evidence.allocated_ids.len() > limits.max_targets as usize
            || evidence
                .targets
                .iter()
                .chain(&evidence.allocated_ids)
                .any(|id| !bounded(id, 512))
            || evidence.allocated_ids.iter().collect::<BTreeSet<_>>().len()
                != evidence.allocated_ids.len()
        {
            return Err(OperationError::Invalid);
        }
        if coordinated {
            if scopes.is_empty() || scopes.len() > 256 || scopes.iter().any(|s| !bounded(s, 2048)) {
                return Err(OperationError::Invalid);
            }
            scopes.extend(evidence.targets.iter().cloned());
            scopes.sort();
            scopes.dedup();
        }
        owner(&mut tx, epoch, true).await?;
        admission_open(&mut tx, job.is_some()).await?;
        let count:i64=sqlx::query_scalar("SELECT count(*) FROM openmis_control.operation WHERE state NOT IN ('completed','failed','cancelled')").fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if count >= i64::from(limits.max_pending) {
            return Err(OperationError::Capacity);
        }
        // A public queued request keeps its tracking identity and original
        // dispatch time when validated native intent is admitted.
        let id:String=sqlx::query_scalar("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,coordinated,publication_scopes,accepted_at,receipt_authorization) SELECT coalesce($12,gen_random_uuid()::text),id,$1,$2,$3,$4,$5,$6,$7,$8,$9,'accepted',$10,$11,coalesce((SELECT created_at FROM openmis_control.job WHERE id=$12),clock_timestamp()),$13 FROM openmis_control.installation WHERE singleton RETURNING id")
            .bind(request.principal).bind(request.idempotency_key).bind(digest).bind(body).bind(request.identity.operation_id).bind(request.identity.target).bind(serde_json::json!(evidence.allocated_ids)).bind(serde_json::json!(evidence.targets)).bind(epoch).bind(coordinated).bind(serde_json::json!(scopes)).bind(job.map(crate::jobs::JobClaim::id)).bind(receipt_authorization).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if coordinated {
            let inserted=sqlx::query("INSERT INTO openmis_control.resource_write(resource,operation_id) SELECT resource,$2 FROM unnest($1::text[]) AS resource ON CONFLICT DO NOTHING").bind(&evidence.targets).bind(&id).execute(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
            if inserted.rows_affected() != evidence.targets.len() as u64 {
                return Err(OperationError::Conflict);
            }
            crate::publication::reserve(&mut tx, &id, &scopes).await?;
        }
        crate::participant::reserve(&mut tx, &id, epoch, &evidence.participants).await?;
        if let Some(claim) = job {
            crate::jobs::control::attach(&mut tx, claim, &id).await?;
        }
        let operation = load(&mut tx, &id)
            .await?
            .ok_or(OperationError::Unavailable)?;
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(Admission {
            operation,
            replayed: false,
        })
    }
    pub async fn transition_operation(
        &self,
        id: &str,
        revision: i64,
        epoch: i64,
        next: OperationState,
        decision: Option<&DecisionPermit>,
        publication: Option<&PublicationPermit>,
    ) -> Result<OperationRecord, OperationError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        sqlx::query("SELECT id FROM openmis_control.operation WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| OperationError::Unavailable)?;
        let current = load(&mut tx, id).await?.ok_or(OperationError::Conflict)?;
        if next == OperationState::Preparing {
            owner(&mut tx, epoch, true).await?;
        } else {
            resolution_owner(&mut tx, epoch, true).await?;
        }
        if current.owner_epoch != epoch {
            return Err(OperationError::StaleOwner);
        }
        if current.revision != revision {
            return Err(OperationError::Conflict);
        }
        if !current.state.allows(next) {
            return Err(OperationError::IllegalTransition);
        }
        let outcome = if let Some(required) = next.required_decision() {
            let permit = decision.ok_or(OperationError::DecisionRequired)?;
            if permit.operation_id != id
                || permit.epoch != epoch
                || permit.outcome != required
                || current
                    .decision
                    .is_some_and(|existing| existing != required)
            {
                return Err(OperationError::DecisionRequired);
            }
            Some(required)
        } else {
            current.decision
        };
        if next.terminal()
            && publication.is_none_or(|permit| permit.operation_id != id || permit.epoch != epoch)
        {
            return Err(OperationError::PublicationRequired);
        }
        let (result_body, result_identity) = if next == OperationState::Completed {
            let permit = decision.ok_or(OperationError::DecisionRequired)?;
            (
                Some(
                    permit
                        .result_body
                        .as_deref()
                        .ok_or(OperationError::DecisionRequired)?,
                ),
                Some(
                    permit
                        .result_identity
                        .as_ref()
                        .ok_or(OperationError::DecisionRequired)?,
                ),
            )
        } else {
            (None, None)
        };
        let error_code = if matches!(next, OperationState::Failed | OperationState::Cancelled) {
            decision.and_then(|permit| permit.error_code.as_deref())
        } else {
            None
        };
        if next == OperationState::Failed && error_code.is_none() {
            return Err(OperationError::DecisionRequired);
        }
        sqlx::query("UPDATE openmis_control.operation SET state=$2,revision=revision+1,decision=$3,intended_result_body=CASE WHEN $7 THEN NULL ELSE intended_result_body END,result_body=$4,result_identity=$5,error_code=$6,updated_at=clock_timestamp(),completed_at=CASE WHEN $7 THEN clock_timestamp() ELSE NULL END WHERE id=$1")
            .bind(id).bind(next.as_str()).bind(outcome.map(Outcome::as_str)).bind(result_body).bind(result_identity).bind(error_code).bind(next.terminal()).execute(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        let updated = load(&mut tx, id)
            .await?
            .ok_or(OperationError::Unavailable)?;
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(updated)
    }
    /// Seven days is the public receipt retention floor. Tombstone keys, request
    /// digests, targets, allocations and stable result identities are never deleted.
    pub async fn prune_operation_results(&self, batch_size: u32) -> Result<u64, OperationError> {
        if !(1..=1024).contains(&batch_size) {
            return Err(OperationError::Invalid);
        }
        let result=sqlx::query("WITH candidates AS (SELECT id FROM openmis_control.operation WHERE state='completed' AND NOT result_pruned AND completed_at<=clock_timestamp()-interval '7 days' ORDER BY completed_at LIMIT $1 FOR UPDATE SKIP LOCKED) UPDATE openmis_control.operation o SET result_body=NULL,request_body=NULL,intended_result_body=NULL,result_pruned=true,revision=revision+1,updated_at=clock_timestamp() FROM candidates c WHERE o.id=c.id")
            .bind(i64::from(batch_size)).execute(&self.pool).await.map_err(|_|OperationError::Unavailable)?;
        Ok(result.rows_affected())
    }
}

// A sealed queued-job claim may drain after admission closes. Its epoch, lease,
// request digest and permanent identity are rechecked atomically by jobs::attach.
async fn admission_open(connection: &mut PgConnection, queued: bool) -> Result<(), OperationError> {
    if queued {
        return Ok(());
    }
    let open: bool = sqlx::query_scalar(
        "SELECT admission_open FROM openmis_control.installation WHERE singleton",
    )
    .fetch_one(connection)
    .await
    .map_err(|_| OperationError::Unavailable)?;
    if open {
        Ok(())
    } else {
        Err(OperationError::StaleOwner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_graph_has_no_terminal_restart_or_commit_to_abort_path() {
        use OperationState::*;
        let states = [
            Accepted,
            Preparing,
            Prepared,
            CommitDecided,
            Committing,
            Completed,
            AbortDecided,
            Aborting,
            Failed,
            Cancelled,
            Recovering,
        ];
        for state in [Completed, Failed, Cancelled] {
            for next in states {
                assert!(!state.allows(next));
            }
        }
        for state in [CommitDecided, Committing] {
            assert!(!state.allows(AbortDecided));
            assert!(!state.allows(Aborting));
        }
        assert!(Prepared.allows(CommitDecided));
        assert!(Recovering.allows(CommitDecided));
        assert!(!Recovering.allows(Preparing));
    }
    #[test]
    fn canonical_request_identity_preserves_exact_values_and_preconditions() {
        let mut a = OperationRequest {
            principal: "actor".into(),
            idempotency_key: "0123456789abcdef".into(),
            identity: RequestIdentity {
                operation_id: "update_entity".into(),
                target: "entity-1".into(),
                payload: serde_json::from_str("{\"b\":123456789012345678901234567890,\"a\":null}")
                    .unwrap(),
                preconditions: BTreeMap::new(),
            },
        };
        let first = encode(&a).unwrap().1;
        a.identity.payload =
            serde_json::from_str("{\"a\":null,\"b\":123456789012345678901234567890}").unwrap();
        assert_eq!(first, encode(&a).unwrap().1);
        a.identity
            .preconditions
            .insert("entity-1".into(), "revision".into());
        assert_ne!(first, encode(&a).unwrap().1);
    }
}
