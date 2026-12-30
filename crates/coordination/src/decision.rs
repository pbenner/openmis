//! An immutable decision is committed independently of every prepared participant.
//! Large result payloads remain on the prunable operation receipt, while the decision
//! permanently retains only its digest and stable result identity.
use crate::{
    control::ControlStore,
    operation::{self, DecisionPermit, OperationError, OperationState, Outcome},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionError {
    Invalid,
    Unavailable,
    Conflict,
    NotPrepared,
    StaleOwner,
}
impl fmt::Display for DecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Decision: {self:?}")
    }
}
impl std::error::Error for DecisionError {}
impl From<OperationError> for DecisionError {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::StaleOwner => Self::StaleOwner,
            _ => Self::Unavailable,
        }
    }
}
pub struct DecisionInput {
    pub outcome: Outcome,
    pub result_body: Option<String>,
    pub result_identity: Option<Value>,
    pub error_code: Option<String>,
    pub max_result_bytes: u32,
}
#[derive(Debug)]
pub struct DecisionRecord {
    pub outcome: Outcome,
    pub fencing_epoch: i64,
    pub decided_at: i64,
}
impl fmt::Debug for DecisionPermit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecisionPermit")
            .field("operation_id", &self.operation_id)
            .field("outcome", &self.outcome)
            .field("payloads", &"[REDACTED]")
            .finish()
    }
}
pub(crate) fn validate(input: &mut DecisionInput) -> Result<Option<Vec<u8>>, DecisionError> {
    if !(1..=2_147_483_648).contains(&input.max_result_bytes)
        || input.error_code.as_ref().is_some_and(|code| {
            code.is_empty()
                || code.len() > 128
                || !code
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
    {
        return Err(DecisionError::Invalid);
    }
    match input.outcome {
        Outcome::Abort => {
            if input.result_body.is_some() || input.result_identity.is_some() {
                return Err(DecisionError::Invalid);
            }
            Ok(None)
        }
        Outcome::Commit => {
            if input.error_code.is_some() {
                return Err(DecisionError::Invalid);
            }
            let body = input.result_body.as_ref().ok_or(DecisionError::Invalid)?;
            if body.len() > input.max_result_bytes as usize {
                return Err(DecisionError::Invalid);
            }
            let mut parsed: Value =
                serde_json::from_str(body).map_err(|_| DecisionError::Invalid)?;
            let identity = input
                .result_identity
                .as_ref()
                .and_then(Value::as_object)
                .ok_or(DecisionError::Invalid)?;
            if !parsed.is_object()
                || identity
                    .keys()
                    .any(|key| !matches!(key.as_str(), "kind" | "id" | "revision"))
                || !["kind", "id"].iter().all(|key| {
                    identity
                        .get(*key)
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.is_empty() && value.len() <= 512)
                })
                || identity
                    .get("revision")
                    .is_some_and(|value| !value.is_string())
                || parsed.get("kind") != identity.get("kind")
            {
                return Err(DecisionError::Invalid);
            }
            parsed.sort_all_objects();
            let body = serde_json::to_string(&parsed).map_err(|_| DecisionError::Invalid)?;
            let digest = Sha256::digest(body.as_bytes()).to_vec();
            input.result_body = Some(body);
            Ok(Some(digest))
        }
    }
}
impl ControlStore {
    /// Recovery obtains the persisted intended result without reconstructing or
    /// executing the original business request. Ownership must already be valid.
    pub async fn decision_permit(
        &self,
        id: &str,
        epoch: i64,
    ) -> Result<Option<DecisionPermit>, DecisionError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| DecisionError::Unavailable)?;
        let actual: Option<i64> = sqlx::query_scalar(
            "SELECT owner_epoch FROM openmis_control.operation WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| DecisionError::Unavailable)?;
        operation::resolution_owner(&mut tx, epoch, true).await?;
        if actual != Some(epoch) {
            return Err(DecisionError::StaleOwner);
        }
        crate::jobs::control::guard_operation(&mut tx, id, epoch).await?;
        let row=sqlx::query("SELECT d.*,coalesce(o.intended_result_body,o.result_body) AS body FROM openmis_control.decision d JOIN openmis_control.operation o ON o.id=d.operation_id WHERE d.operation_id=$1").bind(id).fetch_optional(&mut *tx).await.map_err(|_|DecisionError::Unavailable)?;
        let permit = row
            .map(|row| {
                Ok(DecisionPermit {
                    operation_id: id.into(),
                    epoch,
                    outcome: match row.get::<&str, _>("outcome") {
                        "commit" => Outcome::Commit,
                        "abort" => Outcome::Abort,
                        _ => return Err(DecisionError::Unavailable),
                    },
                    result_body: row.get("body"),
                    result_identity: row.get("result_identity"),
                    error_code: row.get("error_code"),
                })
            })
            .transpose()?;
        tx.commit().await.map_err(|_| DecisionError::Unavailable)?;
        Ok(permit)
    }
    pub async fn decision(&self, id: &str) -> Result<Option<DecisionRecord>, DecisionError> {
        let row=sqlx::query("SELECT outcome,fencing_epoch,floor(extract(epoch FROM decided_at))::bigint AS seconds FROM openmis_control.decision WHERE operation_id=$1").bind(id).fetch_optional(&self.pool).await.map_err(|_|DecisionError::Unavailable)?;
        row.map(|row| {
            Ok(DecisionRecord {
                outcome: match row.get::<&str, _>("outcome") {
                    "commit" => Outcome::Commit,
                    "abort" => Outcome::Abort,
                    _ => return Err(DecisionError::Unavailable),
                },
                fencing_epoch: row.get("fencing_epoch"),
                decided_at: row.get("seconds"),
            })
        })
        .transpose()
    }
    pub async fn record_decision(
        &self,
        id: &str,
        epoch: i64,
        input: DecisionInput,
    ) -> Result<DecisionPermit, DecisionError> {
        self.record_decision_inner(id, epoch, input, false).await
    }
    pub(crate) async fn record_recovery_abort(
        &self,
        id: &str,
        epoch: i64,
    ) -> Result<DecisionPermit, DecisionError> {
        self.recovery_ownership(epoch)
            .await
            .map_err(|_| DecisionError::StaleOwner)?;
        self.record_decision_inner(
            id,
            epoch,
            DecisionInput {
                outcome: Outcome::Abort,
                result_body: None,
                result_identity: None,
                error_code: Some("recovered_without_decision".into()),
                max_result_bytes: 1,
            },
            true,
        )
        .await
    }
    async fn record_decision_inner(
        &self,
        id: &str,
        epoch: i64,
        mut input: DecisionInput,
        recovery: bool,
    ) -> Result<DecisionPermit, DecisionError> {
        let mut digest = validate(&mut input)?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| DecisionError::Unavailable)?;
        sqlx::query("SELECT id FROM openmis_control.operation WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| DecisionError::Unavailable)?;
        if recovery {
            operation::resolution_owner(&mut tx, epoch, true).await?;
            let blocked: bool = sqlx::query_scalar(
                "SELECT mode='blocked' FROM openmis_control.installation WHERE singleton",
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| DecisionError::Unavailable)?;
            if !blocked {
                return Err(DecisionError::StaleOwner);
            }
        } else {
            operation::owner(&mut tx, epoch, true).await?;
        }
        let op = operation::load(&mut tx, id)
            .await?
            .ok_or(DecisionError::Conflict)?;
        if op.owner_epoch != epoch {
            return Err(DecisionError::StaleOwner);
        }
        crate::jobs::control::guard_operation(&mut tx, id, epoch).await?;
        let old=sqlx::query("SELECT d.*,coalesce(o.intended_result_body,o.result_body) AS body,to_char(d.decided_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS attribution_at FROM openmis_control.decision d JOIN openmis_control.operation o ON o.id=d.operation_id WHERE d.operation_id=$1").bind(id).fetch_optional(&mut *tx).await.map_err(|_|DecisionError::Unavailable)?;
        if op.cancel_requested {
            input.outcome = Outcome::Abort;
            input.result_body = None;
            input.result_identity = None;
            input.error_code = Some("cancelled".into());
            digest = None;
        }
        if let Some(old) = old {
            if input.outcome == Outcome::Commit
                && old.get::<&str, _>("outcome") == "commit"
                && let Some(body) = crate::file_extensions::complete_receipt_in(
                    &mut tx,
                    &op,
                    input.result_body.as_deref(),
                    old.get("attribution_at"),
                )
                .await
                .map_err(|e| {
                    if e == crate::management::ManagementError::Unavailable {
                        DecisionError::Unavailable
                    } else {
                        DecisionError::Conflict
                    }
                })?
            {
                input.result_body = Some(body);
                digest = validate(&mut input)?;
            }
            if old.get::<&str, _>("outcome") != input.outcome.as_str()
                || old.get::<Option<Vec<u8>>, _>("result_digest") != digest
                || old.get::<Option<Value>, _>("result_identity") != input.result_identity
                || old.get::<Option<String>, _>("error_code") != input.error_code
            {
                return Err(DecisionError::Conflict);
            }
            return Ok(DecisionPermit {
                operation_id: id.into(),
                epoch,
                outcome: input.outcome,
                result_body: old.get("body"),
                result_identity: input.result_identity,
                error_code: input.error_code,
            });
        }
        if input.outcome == Outcome::Commit {
            match crate::model_activation::check_commit_in(
                &mut tx,
                &op,
                input.result_body.as_deref(),
                input.result_identity.as_ref(),
            )
            .await
            {
                Ok(()) => {}
                Err(crate::management::ManagementError::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    // Participants may already be prepared. Invalidated source
                    // evidence gets a durable abort, never an undecided commit.
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("model_activation_invalidated".into());
                    digest = None;
                }
            }
        }
        if input.outcome == Outcome::Commit {
            match crate::process_submission::check_commit_in(
                &mut tx,
                &op,
                input.result_body.as_deref(),
                input.result_identity.as_ref(),
            )
            .await
            {
                Ok(()) => {}
                Err(crate::management::ManagementError::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("invalid_process_context".into());
                    digest = None;
                }
            }
        }
        if input.outcome == Outcome::Commit {
            match crate::file_extensions::check_commit_in(
                &mut tx,
                &op,
                input.result_body.as_deref(),
                input.result_identity.as_ref(),
            )
            .await
            {
                Ok(()) => {}
                Err(crate::management::ManagementError::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("invalid_file_extension".into());
                    digest = None;
                }
            }
        }
        if input.outcome == Outcome::Commit {
            match crate::transfers::check_commit_in(
                &mut tx,
                &op,
                input.result_body.as_deref(),
                input.result_identity.as_ref(),
            )
            .await
            {
                Ok(()) => {}
                Err(crate::transfers::Error::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("invalid_transfer_publication".into());
                    digest = None;
                }
            }
        }
        if input.outcome == Outcome::Commit {
            match crate::file_identities::check_commit_in(&mut tx, &op).await {
                Ok(()) => {}
                Err(crate::management::ManagementError::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("invalid_file_identity".into());
                    digest = None;
                }
            }
        }
        let declared: bool = sqlx::query_scalar(
            "SELECT participants_declared FROM openmis_control.operation WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| DecisionError::Unavailable)?;
        if !declared {
            return Err(DecisionError::NotPrepared);
        }
        if input.outcome == Outcome::Commit {
            let not_prepared:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1 AND state<>'prepared')").bind(id).fetch_one(&mut *tx).await.map_err(|_|DecisionError::Unavailable)?;
            if not_prepared {
                return Err(DecisionError::NotPrepared);
            }
        }
        let decided_at: String = sqlx::query_scalar("SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')").fetch_one(&mut *tx).await.map_err(|_| DecisionError::Unavailable)?;
        if input.outcome == Outcome::Commit {
            match crate::file_extensions::complete_receipt_in(
                &mut tx,
                &op,
                input.result_body.as_deref(),
                &decided_at,
            )
            .await
            {
                Ok(Some(body)) => {
                    input.result_body = Some(body);
                    match validate(&mut input) {
                        Ok(value) => digest = value,
                        Err(_) => {
                            input.outcome = Outcome::Abort;
                            input.result_body = None;
                            input.result_identity = None;
                            input.error_code = Some("invalid_file_extension".into());
                            digest = None;
                        }
                    }
                }
                Ok(None) => {}
                Err(crate::management::ManagementError::Unavailable) => {
                    return Err(DecisionError::Unavailable);
                }
                Err(_) => {
                    input.outcome = Outcome::Abort;
                    input.result_body = None;
                    input.result_identity = None;
                    input.error_code = Some("invalid_file_extension".into());
                    digest = None;
                }
            }
        }
        let next = match input.outcome {
            Outcome::Commit => OperationState::CommitDecided,
            Outcome::Abort => OperationState::AbortDecided,
        };
        // A control-only intent has an explicitly declared empty participant set.
        let control_only: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| DecisionError::Unavailable)?;
        if !op.state.allows(next) && !(control_only && op.state == OperationState::Accepted) {
            return Err(DecisionError::Conflict);
        }
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity,error_code,decided_at) VALUES($1,$2,$3,$4,$5,$6,$7::text::timestamptz)").bind(id).bind(input.outcome.as_str()).bind(epoch).bind(digest).bind(&input.result_identity).bind(&input.error_code).bind(decided_at).execute(&mut *tx).await.map_err(|_|DecisionError::Unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET decision=$2,state=$3,intended_result_body=$4,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(id).bind(input.outcome.as_str()).bind(next.as_str()).bind(&input.result_body).execute(&mut *tx).await.map_err(|_|DecisionError::Unavailable)?;
        tx.commit().await.map_err(|_| DecisionError::Unavailable)?;
        Ok(DecisionPermit {
            operation_id: id.into(),
            epoch,
            outcome: input.outcome,
            result_body: input.result_body,
            result_identity: input.result_identity,
            error_code: input.error_code,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn commit(body: &str) -> DecisionInput {
        DecisionInput {
            outcome: Outcome::Commit,
            result_body: Some(body.into()),
            result_identity: Some(json!({"kind":"entity","id":"result"})),
            error_code: None,
            max_result_bytes: 4096,
        }
    }
    #[test]
    fn result_digest_is_canonical_and_preserves_exact_numbers() {
        let mut a = commit(r#"{"kind":"entity","value":{"b":9007199254740993,"a":1}}"#);
        let mut b = commit(r#"{"value":{"a":1,"b":9007199254740993},"kind":"entity"}"#);
        assert_eq!(validate(&mut a).unwrap(), validate(&mut b).unwrap());
        assert_eq!(a.result_body, b.result_body);
        assert!(a.result_body.unwrap().contains("9007199254740993"));
    }
    #[test]
    fn decisions_require_consistent_bounded_result_identity() {
        for body in ["null", "[]", r#"{"kind":"file"}"#, "broken"] {
            assert_eq!(validate(&mut commit(body)), Err(DecisionError::Invalid));
        }
        let mut input = commit(r#"{"kind":"entity"}"#);
        input.max_result_bytes = 1;
        assert_eq!(validate(&mut input), Err(DecisionError::Invalid));
        input.max_result_bytes = 4096;
        input.result_identity = Some(json!({"kind":"entity","id":"result","approval":true}));
        assert_eq!(validate(&mut input), Err(DecisionError::Invalid));
        input.outcome = Outcome::Abort;
        assert_eq!(validate(&mut input), Err(DecisionError::Invalid));
        input.result_body = None;
        input.result_identity = None;
        assert_eq!(validate(&mut input), Ok(None));
    }
}
