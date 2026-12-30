use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{ResultVerifier, Verification},
    operation::Outcome,
};
use std::collections::BTreeSet;
impl ResultVerifier for AfsTransferServices {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let d = &self.deps;
        if v.operation.operation_id != "finalize_transfer" {
            return Err(CoordinatorError::Verification);
        }
        d.storage
            .verify_publication(&v.operation.id, v.operation.owner_epoch, v.outcome)
            .await?;
        let committed = v.outcome == Outcome::Commit;
        let Some(intent) = d
            .control
            .transfer_publication_intent(&v.operation.id)
            .await
            .map_err(transfer_error)?
        else {
            return if committed {
                Err(CoordinatorError::Verification)
            } else {
                Ok(())
            };
        };
        if intent.format != FORMAT
            || v.operation.target != format!("transfer:{}", intent.transfer_id)
        {
            return Err(CoordinatorError::Verification);
        }
        let input: VerificationInput = serde_json::from_value(intent.verification)
            .map_err(|_| CoordinatorError::Verification)?;
        let changes = d
            .control
            .file_binding_intent(&v.operation.id)
            .await
            .map_err(control_error)?
            .ok_or(CoordinatorError::Verification)?;
        let allocations: BTreeSet<_> = v.operation.allocated_ids.iter().collect();
        if input.paths.is_empty()
            || input.paths.len() > 256
            || changes.len() != input.paths.len()
            || intent.resources.len() != input.paths.len()
            || input
                .catalog
                .allocated_ids()?
                .iter()
                .any(|id| !allocations.contains(id))
        {
            return Err(CoordinatorError::Verification);
        }
        let unique: BTreeSet<_> = input.paths.iter().map(|p| &p.file_id).collect();
        if unique.len() != input.paths.len() {
            return Err(CoordinatorError::Verification);
        }
        for ((path, change), resource) in input.paths.iter().zip(&changes).zip(&intent.resources) {
            let after = change
                .after
                .as_ref()
                .ok_or(CoordinatorError::Verification)?;
            if path.file_id != after.id
                || path.after != after.object_key
                || path.before != change.before.as_ref().map(|b| b.object_key.clone())
                || after.resource != d.storage.resource()
                || resource.kind != openmis_coordination::transfers::PublishedKind::EntityFile
                || resource.id != after.id
                || (change.before.is_none() && !allocations.contains(&after.id))
            {
                return Err(CoordinatorError::Verification);
            }
            let actual = d.storage.inspect_object(&path.path).await?;
            let expected = if committed {
                Some(path.after.clone())
            } else {
                path.before.clone()
            };
            if actual.map(|v| v.key()) != expected {
                return Err(CoordinatorError::Verification);
            }
        }
        let mut main = read_transaction(&d.native.pool).await?;
        input.catalog.verify_main_in(&mut main, committed).await?;
        main.commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let messages = d
            .native
            .settings
            .messages
            .as_ref()
            .ok_or(CoordinatorError::Verification)?;
        let mut message = read_transaction(&messages.pool).await?;
        d.catalog
            .verify_messages_in(&input.catalog, &mut message, committed)
            .await?;
        message
            .commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let mut pathinfo = read_transaction(&self.settings.pathinfo.pool).await?;
        d.catalog
            .verify_pathinfo_in(&input.catalog, &mut pathinfo)
            .await?;
        pathinfo
            .commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if committed {
            let body = v.result_body.ok_or(CoordinatorError::Verification)?;
            dto::OperationResult::from_json(body).map_err(|_| CoordinatorError::Verification)?;
            let body: Value =
                serde_json::from_str(body).map_err(|_| CoordinatorError::Verification)?;
            if body["kind"] != "transfer"
                || body["value"]["id"] != intent.transfer_id
                || body["value"]["published_resources"]
                    != serde_json::to_value(intent.resources)
                        .map_err(|_| CoordinatorError::Verification)?
                || v.result_identity
                    != Some(&serde_json::json!({"kind":"transfer","id":intent.transfer_id}))
            {
                return Err(CoordinatorError::Verification);
            }
        }
        Ok(())
    }
}
async fn read_transaction(
    pool: &sqlx::PgPool,
) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, CoordinatorError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    Ok(tx)
}
