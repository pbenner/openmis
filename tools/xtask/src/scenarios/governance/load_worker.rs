//! Persistent fixture worker inside the already fenced native generation.
//! It uses the production queue, lease maintenance, coordinator and dispatcher.
use super::{
    services::Context,
    settings::{Action, Settings},
};
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorLimits},
    operation::OperationLimits,
    participant::{PgInventory, PgParticipantSettings},
    storage_participant::StorageInventory,
};
use openmis_server::{
    services::native::NativeDispatcher,
    worker::{Worker, WorkerLimits, WorkerMode},
};
use serde_json::json;
use std::{io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc, time::Duration};

pub(super) async fn run(settings: &Settings, base: &Path) -> Result<(), String> {
    let Action::LoadDispatch {
        participants,
        main_resource,
        ready_file,
        pool_metrics_file,
    } = &settings.action
    else {
        return Err("Load worker settings required".into());
    };
    let records = settings
        .core
        .records
        .as_ref()
        .ok_or("Native record services required")?;
    if participants.is_empty()
        || participants.len() > 3
        || records.main_resource != *main_resource
        || !participants.iter().any(|p| &p.resource == main_resource)
        || !ready_file.is_absolute()
    {
        return Err("Explicit native participants and fresh load readiness required".into());
    }
    let context = Context::open(&settings.core, base).await?;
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
    let storage = match &settings.core.files {
        Some(config) => context
            .file_services(&settings.core, config, base, None)
            .await?
            .inventory
            .take()
            .ok_or("Native storage inventory missing")?,
        None => StorageInventory::open(context.store.clone(), vec![], None)
            .await
            .map_err(|_| "Unexpected native storage participant state")?,
    };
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
            None,
        )
        .await
        .map_err(|_| "Native load coordinator generation rejected")?,
    );
    let services = context.record_services(records, base).await?;
    let dispatcher = Arc::new(NativeDispatcher::new(coordinator, services));
    let owner = context
        .queue
        .new_worker_identity()
        .await
        .map_err(|_| "Worker identity unavailable")?;
    let worker = Worker::new(
        context.queue.clone(),
        owner,
        WorkerMode::Dispatch(settings.core.epoch),
        WorkerLimits {
            max_concurrent: 1,
            poll_interval: Duration::from_millis(10),
            heartbeat_interval: Duration::from_secs(30),
            job_deadline: Duration::from_secs(300),
            shutdown_grace: Duration::from_secs(330),
        },
        dispatcher,
    )
    .map_err(|_| "Invalid native load worker limits")?;
    let metrics = super::load_metrics::start(pool_metrics_file, &context, None)?;
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|_| "Cannot bind load worker shutdown")?;
    let value = json!({"format":"openmis.load-worker/1","fixture_only":true,"pid":std::process::id(),
        "epoch":settings.core.epoch,"installation_id":settings.core.installation,
        "max_concurrent":1,"scope":"native-record-operations"});
    let mut ready = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(ready_file)
        .map_err(|_| "Fresh private load worker readiness file required")?;
    writeln!(ready, "{value}")
        .and_then(|()| ready.sync_all())
        .map_err(|_| "Cannot persist load worker readiness")?;
    let result = worker
        .run(async move {
            tokio::select! { _=terminate.recv()=>{}, _=tokio::signal::ctrl_c()=>{} }
        })
        .await
        .map_err(|_| "Native load worker stopped with unresolved work".to_owned());
    metrics.abort();
    result
}
