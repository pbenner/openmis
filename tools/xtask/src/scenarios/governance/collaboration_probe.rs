//! Operator-only calls to the production pruning and fenced job-ownership APIs.
use super::{
    services::Context,
    settings::{Action, Settings},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    PruneResults,
    UnfencedRecovery,
}

pub(super) async fn run(settings: &Settings, base: &Path) -> Result<Value, String> {
    let Action::CollaborationProbe { probe } = &settings.action else {
        return Err("Explicit collaboration fixture probe required".into());
    };
    let context = Context::open(&settings.core, base).await?;
    match probe {
        Kind::PruneResults => {
            let count = context
                .store
                .prune_operation_results(64)
                .await
                .map_err(|_| "Receipt pruning failed")?;
            Ok(json!({"fixture_only":true,"pruned_results":count}))
        }
        Kind::UnfencedRecovery => {
            let owner = context
                .queue
                .new_worker_identity()
                .await
                .map_err(|_| "Probe worker identity unavailable")?;
            let reclaimed = context.queue.reclaim_fenced(settings.core.epoch + 1).await;
            let claimed = context
                .queue
                .claim_recovery(settings.core.epoch, &owner, &["update_entity".into()])
                .await;
            if reclaimed.is_ok() || claimed.is_ok() {
                return Err("Unfenced recovery unexpectedly accepted".into());
            }
            Ok(
                json!({"fixture_only":true,"unfenced_reclaim_rejected":true,"unfenced_recovery_claim_rejected":true}),
            )
        }
    }
}
