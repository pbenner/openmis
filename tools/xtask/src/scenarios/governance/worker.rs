//! The only governance harness process receiving native mutation credentials.
//! It runs inside the existing physically fenced generation container.
use super::{
    services::{BUDGET, Context},
    settings::{Action, Settings},
};
use openmis_coordination::{
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits, CoordinatorObserver,
        CoordinatorPoint, ResultVerifier,
    },
    operation::OperationLimits,
    participant::{PgInventory, PgParticipantSettings},
    storage_participant::StorageInventory,
};
use openmis_server::{
    services::{
        model_apply::{ModelApplyDispatcher, ModelApplyServices, ModelApplySettings},
        native::NativeDispatcher,
    },
    worker::{DispatchOutcome, JobDispatcher},
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
struct Interrupt {
    point: CoordinatorPoint,
    pause: bool,
    once: AtomicBool,
    observed: Mutex<Vec<Value>>,
}
impl CoordinatorObserver for Interrupt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == self.point && self.once.swap(false, Ordering::SeqCst) {
            self.observed.lock().map_err(|_|CoordinatorError::Unavailable)?.push(json!({"operation_id":event.operation_id,"point":format!("{:?}",event.point),"resource":event.resource}));
            if self.pause {
                // Bounded fixture observation window: the operation really has
                // a durable decision, while participant resolution is paused.
                std::thread::sleep(Duration::from_secs(5));
                Ok(())
            } else {
                Err(CoordinatorError::Interrupted)
            }
        } else {
            Ok(())
        }
    }
}
fn observer(fault: &Option<String>) -> Result<Option<Arc<Interrupt>>, String> {
    let Some(fault) = fault else { return Ok(None) };
    if fault.starts_with("files:") || fault.starts_with("collaboration:") {
        return Ok(None);
    }
    let point = match fault.as_str() {
        "before_commit_decision" => CoordinatorPoint::BeforeDecision,
        "after_commit_decision" | "pause_after_commit_decision" => {
            CoordinatorPoint::DecisionCommitted
        }
        "after_native_commit" => CoordinatorPoint::ParticipantResolved,
        "pause_after_native_commit" => CoordinatorPoint::ParticipantResolved,
        "participant_prepare_failure" => CoordinatorPoint::BeforeParticipantPrepare,
        _ => return Err("Unknown governance interruption point".into()),
    };
    Ok(Some(Arc::new(Interrupt {
        point,
        pause: matches!(
            fault.as_str(),
            "pause_after_commit_decision" | "pause_after_native_commit"
        ),
        once: AtomicBool::new(true),
        observed: Mutex::new(vec![]),
    })))
}
pub(super) async fn dispatch(settings: &Settings, base: &Path) -> Result<Value, String> {
    let Action::Dispatch {
        participants,
        main_resource,
        operation_id,
        fault,
        operation_kind,
        ..
    } = &settings.action
    else {
        return Err("Dispatch settings required".into());
    };
    if participants.is_empty()
        || participants.len() > 3
        || operation_id.is_empty()
        || !participants.iter().any(|p| &p.resource == main_resource)
    {
        return Err("Explicit native participants and operation identity required".into());
    }
    let context = Context::open(&settings.core, base).await?;
    let interrupt = observer(fault)?;
    let crash = super::file_crash::Crash::from_settings(settings)?;
    let collaboration_crash = super::collaboration_crash::Crash::from_settings(settings)?;
    let mut files = match &settings.core.files {
        Some(config) => Some(
            context
                .file_services(
                    &settings.core,
                    config,
                    base,
                    crash.clone().map(|v| {
                        v as Arc<dyn openmis_coordination::storage_participant::StorageObserver>
                    }),
                )
                .await?,
        ),
        None => None,
    };
    let storage = match files.as_mut() {
        Some(files) => files.inventory.take().ok_or("File inventory missing")?,
        None => StorageInventory::open(context.store.clone(), vec![], None)
            .await
            .map_err(|_| "Unexpected storage participant state")?,
    };
    let pg = participants
        .iter()
        .map(|p| {
            Ok(PgParticipantSettings {
                resource: p.resource.clone(),
                database_url: p.connection.endpoint(base)?,
                database: p.connection.database.clone(),
                role: p.connection.role.clone(),
                system_identifier: p.system_identifier.clone(),
                prepare_budget: 56,
                max_connections: 4,
                statement_timeout_seconds: 60,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let coordinator = Arc::new(
        Coordinator::open(
            context.store.clone(),
            settings.core.epoch,
            PgInventory::connect(pg)
                .await
                .map_err(|_| "Native participant identity rejected")?,
            storage,
            CoordinatorLimits {
                operations: OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 64 * 1024,
                    max_targets: 65_536,
                },
                max_active: 2,
                max_result_bytes: 64 * 1024 * 1024,
            },
            crash
                .map(|v| v as Arc<dyn CoordinatorObserver>)
                .or_else(|| collaboration_crash.map(|v| v as Arc<dyn CoordinatorObserver>))
                .or_else(|| interrupt.clone().map(|v| v as Arc<dyn CoordinatorObserver>)),
        )
        .await
        .map_err(|_| "Coordinator generation rejected")?,
    );
    if let Some(files) = &files {
        let kind = operation_kind
            .as_deref()
            .ok_or("File fixture operation kind required")?;
        if kind == "finalize_transfer" {
            let dispatcher = files
                .transfer_dispatcher(&context, coordinator.clone())
                .await?;
            return execute(
                &context,
                settings,
                coordinator,
                &dispatcher,
                &dispatcher,
                interrupt,
            )
            .await;
        }
        if openmis_coordination::file_mutations::OPERATIONS.contains(&kind) {
            let dispatcher = files.file_dispatcher(&context, coordinator.clone()).await?;
            return execute(
                &context,
                settings,
                coordinator,
                &dispatcher,
                &dispatcher,
                interrupt,
            )
            .await;
        }
    }
    if let Some(records) = &settings.core.records
        && operation_kind.as_deref() != Some("apply_model_preview")
    {
        if records.main_resource != *main_resource {
            return Err("Native record participant binding mismatch".into());
        }
        let services = context.record_services(records, base).await?;
        if operation_kind.as_deref().is_some_and(|kind| {
            openmis_server::services::access_mutations::OPERATIONS.contains(&kind)
        }) {
            let path = settings
                .core
                .access_authentication
                .as_ref()
                .ok_or("Access worker authentication configuration required")?;
            let authentication = openmis_server::auth::settings::AuthConfig::load(
                &crate::fencing::path(base, path)?,
                &std::collections::BTreeMap::new(),
                true,
            )
            .map_err(|_| "Access worker authentication configuration rejected")?;
            let services = openmis_server::services::access_mutations::AccessMutationServices::new(
                services,
                &authentication,
            );
            let dispatcher = openmis_server::services::access_mutations::AccessDispatcher::new(
                coordinator.clone(),
                services.clone(),
            );
            return execute(
                &context,
                settings,
                coordinator,
                &dispatcher,
                &services,
                interrupt,
            )
            .await;
        }
        let dispatcher = NativeDispatcher::new(coordinator.clone(), services.clone());
        return execute(
            &context,
            settings,
            coordinator,
            &dispatcher,
            &services,
            interrupt,
        )
        .await;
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
            max_concurrent: 2,
        },
    )
    .map_err(|_| "Native model service rejected")?;
    let dispatcher = ModelApplyDispatcher::new(coordinator.clone(), services.clone());
    execute(
        &context,
        settings,
        coordinator,
        &dispatcher,
        &services,
        interrupt,
    )
    .await
}
async fn execute<D: JobDispatcher, V: ResultVerifier>(
    context: &Context,
    settings: &Settings,
    coordinator: Arc<Coordinator>,
    dispatcher: &D,
    services: &V,
    interrupt: Option<Arc<Interrupt>>,
) -> Result<Value, String> {
    let Action::Dispatch {
        operation_id,
        resume_decided,
        fault,
        ..
    } = &settings.action
    else {
        return Err("Dispatch settings required".into());
    };
    if *resume_decided {
        if fault.is_some() {
            return Err("Decision resumption cannot inject a new mutation fault".into());
        }
        let execution = coordinator
            .resume_decided(operation_id, services)
            .await
            .map_err(|_| "Durable decision resumption rejected")?;
        let receipt = match execution {
            openmis_coordination::coordinator::Execution::Resolved(proof) => context
                .publication
                .publish(proof)
                .await
                .map_err(|_| "Recovered publication failed")?,
            openmis_coordination::coordinator::Execution::Replay(record)
                if record.state.terminal() =>
            {
                *record
            }
            _ => return Err("Decision remains unresolved".into()),
        };
        context
            .queue
            .reconcile_terminal(64)
            .await
            .map_err(|_| "Recovered queue reconciliation failed")?;
        return Ok(
            json!({"format":"openmis.governance-dispatch/1","fixture_only":true,"operation_id":operation_id,"dispatch_status":"completed","receipt_state":receipt.state,"resumed_durable_decision":true,"compatibility_certified":false}),
        );
    }
    let owner = context
        .queue
        .new_worker_identity()
        .await
        .map_err(|_| "Worker identity unavailable")?;
    let claim = context
        .queue
        .claim(settings.core.epoch, &owner, dispatcher.kinds())
        .await
        .map_err(|_| "Operation claim rejected")?
        .ok_or("No dispatchable model operation")?;
    if claim.id() != operation_id {
        return Err("Unexpected queued operation; no dispatch performed".into());
    }
    let claim = Arc::new(claim);
    let result = openmis_server::worker::maintain_claim(
        &context.queue,
        &claim,
        Duration::from_secs(u64::from(context.queue.lease_seconds()) / 4),
        Duration::from_secs(3600),
        dispatcher.dispatch(context.queue.clone(), claim.clone()),
    )
    .await
    .and_then(std::convert::identity);
    let crash = super::file_crash::Crash::from_settings(settings)?;
    let collaboration_crash = super::collaboration_crash::Crash::from_settings(settings)?;
    let status = match result {
        Ok(DispatchOutcome::Completed) => {
            if let Some(crash) = &collaboration_crash {
                crash.completed("after_publication")?;
            }
            if let Some(crash) = &crash {
                crash.completed("after_publication")?;
            }
            context
                .queue
                .finish(&claim)
                .await
                .map_err(|_| "Receipt completion failed")?;
            if let Some(crash) = &crash {
                crash.completed("response_lost")?;
            }
            if let Some(crash) = &collaboration_crash {
                crash.completed("response_lost")?;
            }
            "completed"
        }
        Ok(DispatchOutcome::Rejected(code)) => {
            context
                .queue
                .reject(&claim, &code)
                .await
                .map_err(|_| "Rejected receipt persistence failed")?;
            "rejected"
        }
        Ok(DispatchOutcome::Recovering) | Err(_) => {
            context
                .queue
                .interrupted(&claim)
                .await
                .map_err(|_| "Interrupted receipt persistence failed")?;
            "recovering"
        }
    };
    let observations = interrupt
        .map(|o| {
            o.observed
                .lock()
                .map(|v| v.clone())
                .map_err(|_| "Interruption observation unavailable")
        })
        .transpose()?
        .unwrap_or_default();
    Ok(
        json!({"format":"openmis.governance-dispatch/1","fixture_only":true,"operation_id":operation_id,"dispatch_status":status,"interruptions":observations,"compatibility_certified":false}),
    )
}
