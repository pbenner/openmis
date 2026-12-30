//! Recover a physically retired Rust handover without reopening write admission.
use super::{Family, HandoverController, HandoverError, OperatorInputs, unavailable};
use serde_json::json;
use sqlx::{Connection, Row};

impl HandoverController {
    /// Resolve staging left behind after retirement but before activation. The
    /// retained isolation preflight identifies removed containers; `retire`
    /// freshly checks absence, exclusive roots and every database fence. A saved
    /// success report alone never grants recovery ownership.
    pub async fn recover_retired(&mut self, input: &OperatorInputs) -> Result<i64, HandoverError> {
        if self.record.source_family != Family::Openmis {
            return Err(HandoverError::Invalid);
        }
        let epoch = self.record.old_epoch;
        let next = epoch.checked_add(1).ok_or(HandoverError::Invalid)?;
        self.retire(input).await?;
        let inventory =
            serde_json::to_value(&self.inventory.fence).map_err(|_| HandoverError::Invalid)?;
        let checks = self.record.verified_checks.clone();
        self.persist(
            "blocked",
            checks.clone(),
            json!(["Retired handover requires recovery; write admission remains closed"]),
        )
        .await?;
        let mut tx = self.connection.begin().await.map_err(unavailable)?;
        let owner = sqlx::query("SELECT id,active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton FOR UPDATE")
            .fetch_one(&mut *tx).await.map_err(unavailable)?;
        if owner.get::<&str, _>("id") != self.installation
            || owner.get::<&str, _>("active_family") != "openmis"
            || owner.get::<i64, _>("epoch") != epoch
            || owner.get::<&str, _>("mode") != "blocked"
            || owner.get::<bool, _>("admission_open")
        {
            return Err(HandoverError::StaleOwner);
        }
        crate::fencing::controller::verify_storage_roots(&mut tx, &self.inventory.fence)
            .await
            .map_err(|_| HandoverError::WrongIdentity)?;
        sqlx::query("INSERT INTO openmis_control.writer_fence(installation_id,old_epoch,inventory) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(&self.installation).bind(epoch).bind(&inventory)
            .execute(&mut *tx).await.map_err(unavailable)?;
        let pending: Option<serde_json::Value> = sqlx::query_scalar("SELECT inventory FROM openmis_control.writer_fence WHERE installation_id=$1 AND old_epoch=$2 AND verified_at IS NULL FOR UPDATE")
            .bind(&self.installation).bind(epoch).fetch_optional(&mut *tx).await.map_err(unavailable)?;
        if pending.as_ref() != Some(&inventory) {
            return Err(HandoverError::WrongIdentity);
        }
        let evidence = json!({"handover_id":self.record.id,"fresh_physical_checks":checks});
        sqlx::query("UPDATE openmis_control.writer_fence SET new_epoch=$3,evidence=$4,verified_at=clock_timestamp() WHERE installation_id=$1 AND old_epoch=$2")
            .bind(&self.installation).bind(epoch).bind(next).bind(evidence)
            .execute(&mut *tx).await.map_err(unavailable)?;
        sqlx::query("UPDATE openmis_control.installation SET epoch=$1 WHERE singleton")
            .bind(next)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(next)
    }
}
