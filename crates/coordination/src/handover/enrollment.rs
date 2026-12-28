//! Adopt the first isolated legacy generation without granting any OpenMIS write
//! ownership. Epoch zero is an unconfigured identity, never a physical generation.
use super::{HandoverError, HandoverInventory, OperatorInputs, unavailable};
use crate::{control::ControlStore, fencing::process};
use sqlx::{Connection, Row};
use std::collections::BTreeSet;
impl ControlStore {
    pub async fn enroll_legacy_generation(
        &self,
        inventory: &HandoverInventory,
        input: &OperatorInputs,
    ) -> Result<(), HandoverError> {
        inventory.validate()?;
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        connection.close_on_drop();
        let id: String =
            sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
        let locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_lock(hashtextextended('openmis-fence:'||$1,0))",
        )
        .bind(&id)
        .fetch_one(&mut *connection)
        .await
        .map_err(unavailable)?;
        if !locked {
            return Err(HandoverError::Busy);
        }
        let mut tx = connection.begin().await.map_err(unavailable)?;
        let row=sqlx::query("SELECT active_family,epoch,mode FROM openmis_control.installation WHERE singleton FOR UPDATE").fetch_one(&mut *tx).await.map_err(unavailable)?;
        if row.get::<&str, _>("active_family") != "openbis"
            || row.get::<i64, _>("epoch") != 0
            || row.get::<&str, _>("mode") != "read_only"
        {
            return Err(HandoverError::StaleOwner);
        }
        let pending: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.handover)")
                .fetch_one(&mut *tx)
                .await
                .map_err(unavailable)?;
        if pending {
            return Err(HandoverError::Busy);
        }
        if input.workers.len() != inventory.fence.workers.len()
            || input
                .workers
                .iter()
                .any(|w| w.installation != id || w.epoch != 1)
            || input
                .workers
                .iter()
                .map(|w| &w.container_id)
                .collect::<BTreeSet<_>>()
                != inventory
                    .fence
                    .workers
                    .iter()
                    .map(|w| &w.container_id)
                    .collect()
        {
            return Err(HandoverError::WrongIdentity);
        }
        process::verify_exclusive_roots(&input.workers)
            .await
            .map_err(|_| HandoverError::Incomplete)?;
        let first = input.workers.first().ok_or(HandoverError::Incomplete)?;
        process::verify_remaining(
            first,
            &input
                .workers
                .iter()
                .map(|w| w.container_id.clone())
                .collect::<Vec<_>>(),
        )
        .await
        .map_err(|_| HandoverError::Incomplete)?;
        for w in &input.workers {
            process::inspect_isolated(w)
                .await
                .map_err(|_| HandoverError::Incomplete)?;
        }
        sqlx::query(
            "UPDATE openmis_control.installation SET epoch=1,admission_open=false WHERE singleton",
        )
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }
}
