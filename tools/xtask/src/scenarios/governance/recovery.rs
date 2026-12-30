//! Reconcile retained record/model decisions without dispatching business work.
use super::{
    services::{BUDGET, Context},
    settings::{Action, Settings},
};
use openmis_coordination::{
    coordinator::{Execution, ResultVerifier},
    recovery::Recovery,
    storage_participant::StorageInventory,
};
use openmis_server::services::model_apply::{ModelApplyServices, ModelApplySettings};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub(super) async fn settle<V: ResultVerifier>(
    context: &Context,
    epoch: i64,
    recovery: &Recovery,
    operation: &str,
    kind: &str,
    verifier: &V,
) -> Result<Value, String> {
    context
        .queue
        .reconcile_terminal(64)
        .await
        .map_err(|_| "Recovery reconciliation failed")?;
    context
        .queue
        .reclaim_fenced(epoch)
        .await
        .map_err(|_| "Unfenced jobs cannot transfer")?;
    let owner = context
        .queue
        .new_worker_identity()
        .await
        .map_err(|_| "Recovery identity unavailable")?;
    let claim = context
        .queue
        .claim_recovery(epoch, &owner, &[kind.to_owned()])
        .await
        .map_err(|_| "Recovery claim rejected")?;
    if let Some(claim) = &claim
        && (claim.id() != operation || claim.operation_id() != Some(operation))
    {
        return Err("Recovery operation identity mismatch".into());
    }
    if claim.is_none()
        && recovery
            .pending(None, 64)
            .await
            .map_err(|_| "Recovery inventory unavailable")?
            .iter()
            .any(|id| id == operation)
    {
        return Err("Pending recovery requires an exact physically fenced job claim".into());
    }
    let work = async {
        let execution = recovery
            .recover(operation, verifier)
            .await
            .map_err(|_| "Recovery failed")?;
        let receipt = match execution {
            Execution::Resolved(proof) if claim.is_some() => context
                .publication
                .publish(proof)
                .await
                .map_err(|_| "Recovered publication failed")?,
            Execution::Replay(r) if r.state.terminal() => *r,
            Execution::Pending { error, .. } => {
                return Err(format!("Recovery remains unresolved: {error}"));
            }
            _ => return Err("Recovery lacks an exact job claim".into()),
        };
        if let Some(claim) = &claim {
            context
                .queue
                .finish(claim)
                .await
                .map_err(|_| "Recovered receipt reconciliation failed")?;
        }
        context
            .queue
            .reconcile_terminal(64)
            .await
            .map_err(|_| "Final recovery reconciliation failed")?;
        let pending = recovery
            .pending(None, 64)
            .await
            .map_err(|_| "Recovery inventory unavailable")?;
        if !pending.is_empty() {
            return Err("Unresolved recovery operations remain".into());
        }
        Ok(
            json!({"format":"openmis.governance-recovery/1", "fixture_only":true,
            "operation_id":operation, "receipt_state":receipt.state, "pending_operations":pending,
            "recovery_epoch":epoch, "business_resubmissions":0, "compatibility_certified":false}),
        )
    };
    if let Some(claim) = &claim {
        openmis_server::worker::maintain_claim(
            &context.queue,
            claim,
            Duration::from_secs(u64::from(context.queue.lease_seconds()) / 4),
            Duration::from_secs(3600),
            work,
        )
        .await
        .map_err(|e| format!("Recovery lease maintenance failed: {e}"))?
    } else {
        work.await
    }
}

/// A separate operator process gets restricted recovery endpoints only after the
/// production fencing controller has retired the old physical generation.
pub(super) async fn run(settings: &Settings, base: &Path) -> Result<Value, String> {
    use openmis_coordination::{participant::PgRecoverySettings, recovery::Recovery};
    let Action::Recover {
        participants,
        main_resource,
        operation_id,
        operation_kind,
        cleanup_staging,
    } = &settings.action
    else {
        return Err("Recovery bindings required".into());
    };
    let context = Context::open(&settings.core, base).await?;
    let mut files = match &settings.core.files {
        Some(config) => Some(
            context
                .file_services(&settings.core, config, base, None)
                .await?,
        ),
        None => None,
    };
    let storage = match files.as_mut() {
        Some(files) => files
            .inventory
            .take()
            .ok_or("File recovery inventory missing")?,
        None => StorageInventory::open(context.store.clone(), vec![], None)
            .await
            .map_err(|_| "Storage inventory rejected")?,
    };
    let pg = participants
        .iter()
        .map(|p| {
            Ok(PgRecoverySettings {
                resource: p.resource.clone(),
                database_url: p.connection.endpoint(base)?,
                database: p.connection.database.clone(),
                role: p.connection.role.clone(),
                system_identifier: p.system_identifier.clone(),
                max_connections: 2,
                statement_timeout_seconds: 60,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let recovery = Recovery::open(
        context.store.clone(),
        settings.core.epoch,
        pg,
        storage,
        1,
        None,
    )
    .await
    .map_err(|_| "Verified physical recovery ownership required")?;
    let kind = operation_kind
        .as_deref()
        .ok_or("Exact recovery operation kind required")?;
    if let Some(files) = &files
        && (kind == "finalize_transfer"
            || openmis_coordination::file_mutations::OPERATIONS.contains(&kind))
    {
        let mut result = files
            .recover(
                &context,
                settings.core.epoch,
                &recovery,
                operation_id,
                operation_kind
                    .as_deref()
                    .ok_or("File recovery operation kind required")?,
            )
            .await?;
        if *cleanup_staging {
            result["cleanup"] = files.cleanup(&context, settings.core.epoch).await?;
        }
        return Ok(result);
    }
    let services = ModelApplyServices::new(
        context.store.clone(),
        context.native.clone(),
        context.access.clone(),
        context.publication.clone(),
        context.policy()?,
        context.verifier(&settings.core)?,
        ModelApplySettings {
            main_resource: main_resource.clone(),
            max_native_bytes: BUDGET,
            deadline: Duration::from_secs(300),
            max_concurrent: 1,
        },
    )
    .map_err(|_| "Recovery result verifier rejected")?;
    let native = match &settings.core.records {
        Some(records)
            if records.main_resource == *main_resource && kind != "apply_model_preview" =>
        {
            Some(context.record_services(records, base).await?)
        }
        Some(records) if records.main_resource != *main_resource => {
            return Err("Native recovery participant binding mismatch".into());
        }
        _ => None,
    };
    if let Some(native) = &native {
        if ![
            "create_entity",
            "update_entity",
            "delete_entity",
            "restore_entity",
            "change_entity_lifecycle",
            "create_relation",
            "delete_relation",
        ]
        .contains(&kind)
        {
            return Err("Unsupported native recovery operation".into());
        }
        settle(
            &context,
            settings.core.epoch,
            &recovery,
            operation_id,
            kind,
            native,
        )
        .await
    } else if kind == "apply_model_preview" {
        settle(
            &context,
            settings.core.epoch,
            &recovery,
            operation_id,
            kind,
            &services,
        )
        .await
    } else {
        Err("Recovery verifier unavailable for operation".into())
    }
}
