//! Durable family transfer. Public requests close admission; only the local
//! controller may verify physical retirement and enable the next generation.
mod activation;
mod controller;
mod enrollment;
mod evidence;
mod native_queue;
mod records;
mod recovery;
mod settlement;
mod storage_audit;
use crate::control::ControlStore;
pub use controller::{HandoverController, HandoverInventory, OperatorInputs};
pub use evidence::EvidenceNote;
pub(crate) use evidence::note_in;
pub use records::*;
pub use settlement::{DrainKind, DrainPath};
use sqlx::{PgConnection, Row};

impl ControlStore {
    pub async fn handover(&self, id: &str) -> Result<Option<Handover>, HandoverError> {
        sqlx::query("SELECT * FROM openmis_control.handover WHERE id=$1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?
            .map(|r| decode(&r))
            .transpose()
    }
    /// Idempotent for the same epoch, target and report. This grants no native
    /// write privilege and does not treat the supplied report ID as approval.
    pub async fn request_handover(
        &self,
        request: HandoverRequest,
    ) -> Result<Handover, HandoverError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let result = request_in(&mut tx, request).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(result)
    }
    /// Abort is a durable stop, never an implicit restoration of either writer.
    pub async fn abort_handover(
        &self,
        id: &str,
        revision: i64,
        reason: &str,
    ) -> Result<Handover, HandoverError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let result = abort_in(&mut tx, id, revision, reason).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(result)
    }
    pub async fn handover_blockers(&self, id: &str) -> Result<Vec<Blocker>, HandoverError> {
        if self.handover(id).await?.is_none() {
            return Err(HandoverError::NotFound);
        }
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        unsettled(&mut connection).await
    }
}
pub(crate) async fn unsettled(
    connection: &mut PgConnection,
) -> Result<Vec<Blocker>, HandoverError> {
    let rows = sqlx::query("SELECT 'operations' AS check_name,count(*) AS count FROM openmis_control.operation WHERE state NOT IN ('completed','failed','cancelled') UNION ALL SELECT 'durable-jobs',count(*) FROM openmis_control.job WHERE state NOT IN ('completed','rejected') UNION ALL SELECT 'publication',count(*) FROM openmis_control.publication_barrier UNION ALL SELECT 'storage-claims',count(*) FROM openmis_control.storage_claim UNION ALL SELECT 'staging-claims',count(*) FROM openmis_control.storage_stage_claim s JOIN openmis_control.operation o ON o.id=s.operation_id WHERE o.state NOT IN ('completed','failed','cancelled') UNION ALL SELECT 'native-resource-claims',count(*) FROM openmis_control.resource_write")
        .fetch_all(connection).await.map_err(unavailable)?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let count = r.get("count");
            (count > 0).then(|| Blocker {
                check: r.get("check_name"),
                count,
            })
        })
        .collect())
}
fn unavailable(_: sqlx::Error) -> HandoverError {
    HandoverError::Unavailable
}
fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}

pub(crate) async fn request_in(
    connection: &mut sqlx::PgConnection,
    request: HandoverRequest,
) -> Result<Handover, HandoverError> {
    if request.expected_epoch < 0
        || request.expected_epoch == i64::MAX
        || !token(&request.compatibility_report_id)
    {
        return Err(HandoverError::Invalid);
    }

    let row=sqlx::query("SELECT id,active_family,epoch,mode FROM openmis_control.installation WHERE singleton FOR UPDATE").fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(HandoverError::StaleOwner)?;
    let installation: String = row.get("id");
    let existing=sqlx::query("SELECT * FROM openmis_control.handover WHERE installation_id=$1 AND old_epoch=$2 AND target_family=$3 AND compatibility_report_id=$4").bind(&installation).bind(request.expected_epoch).bind(request.target_family.as_str()).bind(&request.compatibility_report_id).fetch_optional(&mut *connection).await.map_err(unavailable)?;
    if let Some(row) = existing {
        return decode(&row);
    }
    if row.get::<i64, _>("epoch") != request.expected_epoch {
        return Err(HandoverError::StaleOwner);
    }
    let source = Family::parse(row.get("active_family"))?;
    let fencing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM openmis_control.writer_fence WHERE verified_at IS NULL)",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(unavailable)?;
    if fencing {
        return Err(HandoverError::Busy);
    }
    let pending=sqlx::query("SELECT * FROM openmis_control.handover WHERE completed_at IS NULL AND superseded_by IS NULL FOR UPDATE").fetch_optional(&mut *connection).await.map_err(unavailable)?;
    let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
        .fetch_one(&mut *connection)
        .await
        .map_err(unavailable)?;
    let mut inventory: Option<serde_json::Value> = None;
    let mut checks = serde_json::json!({});
    if let Some(previous) = pending {
        let old = decode(&previous)?;
        let recovered:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.writer_fence WHERE new_epoch=$2 AND $2>$1 AND verified_at IS NOT NULL)").bind(old.old_epoch).bind(request.expected_epoch).fetch_one(&mut *connection).await.map_err(unavailable)?;
        if !recovered && (old.state != HandoverState::Blocked || request.target_family != source) {
            return Err(HandoverError::Conflict);
        }
        if row.get::<&str, _>("mode") != "blocked" {
            return Err(HandoverError::Conflict);
        }
        if !recovered {
            inventory = previous.get("inventory");
            // Carry only the durable isolation preflight so an already
            // removed immutable container can be freshly proved absent.
            // No settlement, assessment, SQL fence or ownership proof carries.
            for key in ["runtime", "isolated_workers", "drain_roots"] {
                if let Some(v) = old.verified_checks.get(key) {
                    checks[key] = v.clone();
                }
            }
            if inventory.is_none() && source == Family::Openmis {
                // No physical retirement began: let existing claims drain
                // under their existing epoch, while new admission stays shut.
                sqlx::query(
                    "UPDATE openmis_control.installation SET mode='enabled' WHERE singleton",
                )
                .execute(&mut *connection)
                .await
                .map_err(unavailable)?;
            }
        }
        sqlx::query("UPDATE openmis_control.handover SET superseded_by=$2,state='blocked',blocking_reasons=$3,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
                .bind(&old.id).bind(&id).bind(serde_json::json!([format!("Superseded by handover {id}; fresh physical verification required")])).execute(&mut *connection).await.map_err(unavailable)?;
    } else if source == request.target_family {
        return Err(HandoverError::Conflict);
    }
    let state = match source {
        Family::Openbis => "draining_legacy",
        Family::Openmis => "draining_openmis",
    };
    let row=sqlx::query("INSERT INTO openmis_control.handover(id,installation_id,source_family,target_family,old_epoch,compatibility_report_id,state,inventory,verified_checks) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *")
            .bind(id).bind(installation).bind(source.as_str()).bind(request.target_family.as_str()).bind(request.expected_epoch).bind(request.compatibility_report_id).bind(state).bind(inventory).bind(checks).fetch_one(&mut *connection).await.map_err(unavailable)?;
    sqlx::query("UPDATE openmis_control.installation SET admission_open=false WHERE singleton")
        .execute(&mut *connection)
        .await
        .map_err(unavailable)?;

    decode(&row)
}

pub(crate) async fn abort_in(
    connection: &mut sqlx::PgConnection,
    id: &str,
    revision: i64,
    reason: &str,
) -> Result<Handover, HandoverError> {
    if reason.is_empty() || reason.len() > 2048 {
        return Err(HandoverError::Invalid);
    }

    sqlx::query("SELECT id FROM openmis_control.installation WHERE singleton FOR UPDATE")
        .execute(&mut *connection)
        .await
        .map_err(unavailable)?;
    let row = sqlx::query("UPDATE openmis_control.handover SET state='blocked',blocking_reasons=$3,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL RETURNING *")
            .bind(id).bind(revision).bind(serde_json::json!([reason])).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(HandoverError::Conflict)?;
    sqlx::query("UPDATE openmis_control.installation SET admission_open=false,mode='blocked' WHERE singleton").execute(&mut *connection).await.map_err(unavailable)?;

    decode(&row)
}
