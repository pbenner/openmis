use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{ResultVerifier, Verification},
    file_mutations::{FORMAT, OPERATIONS},
    operation::Outcome,
};

impl ResultVerifier for FileMutationServices {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let d = &self.deps;
        if !OPERATIONS.contains(&v.operation.operation_id.as_str()) {
            return Err(CoordinatorError::Verification);
        }
        d.storage
            .verify_publication(&v.operation.id, v.operation.owner_epoch, v.outcome)
            .await?;
        let committed = v.outcome == Outcome::Commit;
        let Some(intent) = d
            .control
            .file_mutation_intent(&v.operation.id)
            .await
            .map_err(control_error)?
        else {
            return if committed {
                Err(CoordinatorError::Verification)
            } else {
                Ok(())
            };
        };
        if intent.format != FORMAT || intent.resource != self.resource() {
            return Err(CoordinatorError::Verification);
        }
        let input: VerificationInput = serde_json::from_value(intent.verification)
            .map_err(|_| CoordinatorError::Verification)?;
        if input.objects.len() > 512
            || input
                .catalog
                .allocated_ids()?
                .iter()
                .any(|id| !v.operation.allocated_ids.contains(id))
        {
            return Err(CoordinatorError::Verification);
        }
        for object in &input.objects {
            let actual = d.storage.inspect_object(&object.path).await?;
            let expected = if committed {
                &object.after
            } else {
                &object.before
            };
            if actual.map(|v| v.key()).as_ref() != expected.as_ref() {
                return Err(CoordinatorError::Verification);
            }
        }
        if input.bindings
            != d.control
                .file_binding_intent(&v.operation.id)
                .await
                .map_err(control_error)?
                .unwrap_or_default()
        {
            return Err(CoordinatorError::Verification);
        }
        for change in &input.bindings {
            let binding = change
                .after
                .as_ref()
                .or(change.before.as_ref())
                .ok_or(CoordinatorError::Verification)?;
            if d.control
                .file_binding(&binding.id)
                .await
                .map_err(control_error)?
                != change.before
            {
                return Err(CoordinatorError::Verification);
            }
            if change.before.is_none() && !v.operation.allocated_ids.contains(&binding.id) {
                return Err(CoordinatorError::Verification);
            }
        }
        if let Some(snapshot) = &input.snapshot {
            let extension = d
                .control
                .file_extension_intent(&v.operation.id)
                .await
                .map_err(control_error)?
                .ok_or(CoordinatorError::Verification)?;
            if extension.effect
                != openmis_coordination::file_extensions::ExtensionEffect::Snapshot(
                    snapshot.manifest.clone(),
                )
                || !v.operation.allocated_ids.contains(&snapshot.manifest.id)
            {
                return Err(CoordinatorError::Verification);
            }
            let tree = d
                .storage
                .inspect_tree(&snapshot.root, 16_384, 8_388_608)
                .await?;
            for entry in &snapshot.manifest.entries {
                let selected = openmis_coordination::afs::snapshots::resolve(
                    &entry.storage_reference,
                    &entry.version,
                    self.resource(),
                    &snapshot.root,
                    &tree,
                )
                .map_err(|_| CoordinatorError::Verification)?;
                if selected.is_some() != committed {
                    return Err(CoordinatorError::Verification);
                }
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
            d.control
                .verify_file_mutation_result(
                    &v.operation.id,
                    body,
                    v.result_identity.ok_or(CoordinatorError::Verification)?,
                )
                .await
                .map_err(control_error)?;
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
