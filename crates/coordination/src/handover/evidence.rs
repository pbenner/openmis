//! Public evidence references are useful operator notes. They never add a
//! verified check or replace a fresh physical observation by the local controller.
use super::{Handover, HandoverError, decode, unavailable};
use crate::control::ControlStore;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceNote {
    pub check: String,
    pub observed_value: String,
    pub evidence_ref: String,
    pub observed_at: String,
}
impl ControlStore {
    pub async fn note_handover_evidence(
        &self,
        id: &str,
        revision: i64,
        notes: &[EvidenceNote],
    ) -> Result<Handover, HandoverError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let result = note_in(&mut tx, id, revision, notes).await?;
        tx.commit().await.map_err(unavailable)?;
        Ok(result)
    }
}

pub(crate) async fn note_in(
    connection: &mut sqlx::PgConnection,
    id: &str,
    revision: i64,
    notes: &[EvidenceNote],
) -> Result<Handover, HandoverError> {
    if notes.is_empty()
        || notes.len() > 32
        || notes.iter().any(|n| {
            !super::token(&n.check)
                || n.observed_value.is_empty()
                || n.observed_value.len() > 2048
                || n.evidence_ref.is_empty()
                || n.evidence_ref.len() > 2048
                || n.observed_at.len() > 64
                || n.observed_at.is_empty()
        })
    {
        return Err(HandoverError::Invalid);
    }

    let row=sqlx::query("UPDATE openmis_control.handover SET revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL RETURNING *").bind(id).bind(revision).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(HandoverError::Conflict)?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM openmis_control.handover_note WHERE handover_id=$1",
    )
    .bind(id)
    .fetch_one(&mut *connection)
    .await
    .map_err(unavailable)?;
    if count + notes.len() as i64 > 256 {
        return Err(HandoverError::Invalid);
    }
    for note in notes {
        sqlx::query("INSERT INTO openmis_control.handover_note(handover_id,check_name,observed_value,evidence_ref,observed_at) VALUES($1,$2,$3,$4,$5::text::timestamptz)")
                .bind(id).bind(&note.check).bind(&note.observed_value).bind(&note.evidence_ref).bind(&note.observed_at).execute(&mut *connection).await.map_err(unavailable)?;
    }

    decode(&row)
}
