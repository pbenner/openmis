//! Disposable acceptance worker. Private fixture inputs are separate from application
//! settings; a paused worker must be killed and physically fenced by the parent.
mod evidence;
mod readers;
mod replay;
mod stale;
mod work;
use evidence::{Evidence, Observer};
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    coordinator::{Coordinator, CoordinatorLimits, Execution},
    operation::{OperationLimits, OperationRequest, RequestIdentity},
    participant::{PgInventory, PgParticipantSettings, PgRecoverySettings},
    publication::{Publication, ReadLimits},
    recovery::Recovery,
    storage_participant::{StorageChange, StorageInventory, StorageSettings},
};
use serde::Deserialize;
use serde_json::json;
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::Cursor,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConnectionSpec {
    pub url: String,
    pub database: String,
    pub role: String,
}
impl ConnectionSpec {
    fn settings(&self) -> Result<DatabaseConfig, Box<dyn Error>> {
        Ok(DatabaseConfig::new(
            self.url.clone(),
            self.database.clone(),
            self.role.clone(),
            4,
        )?)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Database {
    pub resource: String,
    pub connection: ConnectionSpec,
    pub system_identifier: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    control: ConnectionSpec,
    databases: Vec<Database>,
    installation: String,
    epoch: i64,
    root: PathBuf,
    principal: String,
    record_id: String,
    original_role: String,
    key: String,
    fault: Option<String>,
    operation_id: Option<String>,
    prepare_budget: u32,
    native_access_url: Option<String>,
    alias_url: Option<String>,
    job_lease_seconds: Option<u32>,
}
impl Config {
    fn request(&self) -> OperationRequest {
        OperationRequest {
            principal: self.principal.clone(),
            idempotency_key: self.key.clone(),
            identity: RequestIdentity {
                operation_id: "update_entity".into(),
                target: self.record_id.clone(),
                payload: json!({"value":1}),
                preconditions: BTreeMap::new(),
            },
        }
    }
    fn storage(&self) -> Result<StorageSettings, Box<dyn Error>> {
        let owner = fs::metadata(&self.root)?;
        Ok(StorageSettings {
            resource: "storage-main".into(),
            installation: self.installation.clone(),
            epoch: self.epoch,
            committed_root: self.root.join("native"),
            state_root: self.root.join("state"),
            staging_root: self.root.join("staging"),
            max_file_bytes: 4096,
            max_changes: 8,
            max_concurrency: 4,
            owner_uid: owner.uid(),
            owner_gid: owner.gid(),
            new_file_mode: 0o600,
            new_directory_mode: 0o700,
        })
    }
}
fn limits() -> OperationLimits {
    OperationLimits {
        max_pending: 64,
        max_request_bytes: 4096,
        max_targets: 8,
    }
}
pub(super) fn publication(store: ControlStore) -> Result<Publication, Box<dyn Error>> {
    Ok(Publication::new(
        store,
        ReadLimits {
            max_resources: 16,
            max_response_bytes: 8192,
            max_active_reads: 2,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(2),
        },
    )?)
}
pub(super) async fn connect(endpoint: &str) -> Result<PgConnection, sqlx::Error> {
    let options: PgConnectOptions = endpoint.parse()?;
    PgConnection::connect_with(&options.disable_statement_logging()).await
}
pub fn run(path: &Path, action: &str) -> Result<(), Box<dyn Error>> {
    let metadata = fs::symlink_metadata(path)?;
    if !path.is_absolute()
        || !metadata.is_file()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.len() > 65536
    {
        return Err("Private fixture config must be a bounded absolute regular file".into());
    }
    let config: Config = serde_json::from_slice(&fs::read(path)?)
        .map_err(|_| "Invalid private fixture worker configuration")?;
    if !config.root.is_absolute()
        || config.databases.len() != 2
        || !config.control.database.starts_with("crash_control_")
        || config.databases.iter().any(|d| {
            !matches!(
                d.connection.database.as_str(),
                "participant_a" | "participant_b"
            )
        })
        || !config
            .original_role
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("Worker requires the isolated scratch fixture profile".into());
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(execute(config, action))
}
async fn execute(config: Config, action: &str) -> Result<(), Box<dyn Error>> {
    if action == "initialize" {
        initialize(&config.control.settings()?, "fixture_runtime").await?;
        return Ok(());
    }
    let store = ControlStore::connect(config.control.settings()?).await?;
    let evidence = Arc::new(Evidence::new(&config.root.join("evidence")));
    if action == "readers" {
        return readers::run(&config, store, &evidence).await;
    }
    if matches!(action, "replay-audit" | "access-audit") {
        return replay::run(&config, store, &evidence, action).await;
    }
    if action == "stale-probes" {
        return stale::probe(&config, &evidence).await;
    }
    let queue = config
        .job_lease_seconds
        .map(|lease_seconds| {
            openmis_coordination::jobs::JobQueue::new(
                store.clone(),
                openmis_coordination::jobs::JobLimits {
                    max_pending: 8,
                    max_running: 2,
                    max_request_bytes: 4096,
                    lease_seconds,
                },
            )
        })
        .transpose()?;
    if action == "lease-probe" {
        let queue = queue.as_ref().ok_or("Missing job fixture")?;
        if queue
            .claim(
                config.epoch,
                "unfenced-successor",
                &["update_entity".into()],
            )
            .await?
            .is_some()
            || queue.reclaim_fenced(config.epoch).await.is_ok()
        {
            return Err("Expired lease admitted an unfenced successor".into());
        }
        evidence.report("lease-probe.json", &json!({"unfenced_takeover":"denied"}))?;
        return Ok(());
    }
    if action == "probe-admission" {
        let mut request = config.request();
        request.idempotency_key.push_str("-fresh");
        let result = store
            .admit_operation(request, config.epoch, limits(), || async {
                Err(openmis_coordination::operation::OperationError::PreconditionFailed)
            })
            .await;
        if !matches!(
            result,
            Err(openmis_coordination::operation::OperationError::StaleOwner)
        ) {
            return Err("Unfenced generation admitted a fresh mutation".into());
        }
        evidence.report(
            "admission.json",
            &json!({"outcome":"blocked","boundary":"durable-operation-admission"}),
        )?;
        return Ok(());
    }
    if action == "register" {
        store.register_installation(&config.installation,json!({"release":"7.0.0","control_only_test":true,"database_versions":{"participant_a":"fixture","participant_b":"fixture"}})).await?;
        return Ok(());
    }
    if action == "cancel" {
        use openmis_coordination::cancellation::{CancellationError, CancellationRequest};
        let id = config
            .operation_id
            .as_deref()
            .ok_or("Missing operation ID")?;
        let operation = store
            .operation_for(&config.principal, id)
            .await?
            .ok_or("Operation missing")?;
        let result = store
            .request_cancellation(
                CancellationRequest {
                    principal: config.principal.clone(),
                    administrator: false,
                    target: id.into(),
                    expected_revision: operation.revision,
                    idempotency_key: format!("cancel-{}", config.key),
                    reason: None,
                },
                limits(),
            )
            .await;
        let outcome = match result {
            Ok(_) => "accepted",
            Err(CancellationError::TooLate) => "too-late",
            Err(_) => return Err("Unexpected cancellation failure".into()),
        };
        evidence.report("cancellation.json", &json!({"outcome":outcome}))?;
        return Ok(());
    }
    if matches!(action, "replay" | "prune-replay") {
        if action == "prune-replay" && store.prune_operation_results(16).await? != 1 {
            return Err("Pruning did not retire the aged completed response".into());
        }
        let replay = store
            .admit_operation(config.request(), config.epoch, limits(), || async {
                Err(openmis_coordination::operation::OperationError::PreconditionFailed)
            })
            .await?;
        if !replay.replayed {
            return Err("Replay invoked fresh business admission".into());
        }
        evidence.event(
            if replay.operation.state == openmis_coordination::operation::OperationState::Completed
            {
                "success-acknowledged"
            } else {
                "receipt-acknowledged"
            },
            Some(&replay.operation.id),
            None,
        )?;
        evidence.report("replay.json",&json!({"operation_id":replay.operation.id,"state":replay.operation.state.as_str(),"allocated_ids":replay.operation.allocated_ids,"result_pruned":replay.operation.result_pruned}))?;
        return Ok(());
    }
    let storage_point = match config.fault.as_deref() {
        Some("after-storage-before-image") if action == "mutate" => {
            Some(openmis_coordination::storage_participant::StoragePoint::BeforeImageMoved)
        }
        Some("after-storage-after-image") if action == "mutate" => {
            Some(openmis_coordination::storage_participant::StoragePoint::AfterImagePublished)
        }
        _ => None,
    };
    let storage_observer = storage_point.map(|point| {
        Arc::new(evidence::StorageFault {
            evidence: evidence.clone(),
            point,
        }) as Arc<dyn openmis_coordination::storage_participant::StorageObserver>
    });
    let storage =
        StorageInventory::open(store.clone(), vec![config.storage()?], storage_observer).await?;
    if action == "bind" {
        return Ok(());
    }
    let observer = Arc::new(Observer {
        evidence: evidence.clone(),
        fault: if action == "mutate" {
            config.fault.clone()
        } else {
            None
        },
    });
    let verifier = work::Verifier(&config);
    let mut active_claim = None;
    let result = if matches!(action, "mutate" | "capacity") {
        let driver = storage.get("storage-main").ok_or("Storage absent")?;
        let before = driver.inspect("existing").await?;
        let content = driver.stage(Cursor::new(b"replacement".to_vec())).await?;
        let databases = config
            .databases
            .iter()
            .map(|d| PgParticipantSettings {
                resource: d.resource.clone(),
                database_url: d.connection.url.clone(),
                database: d.connection.database.clone(),
                role: d.connection.role.clone(),
                system_identifier: d.system_identifier.clone(),
                prepare_budget: config.prepare_budget,
                max_connections: 4,
                statement_timeout_seconds: 5,
            })
            .collect();
        let coordinator = Coordinator::open(
            store.clone(),
            config.epoch,
            PgInventory::connect(databases).await?,
            storage,
            CoordinatorLimits {
                operations: limits(),
                max_active: 2,
                max_result_bytes: 4096,
            },
            Some(observer),
        )
        .await?;
        let work = work::Work {
            id: config.record_id.clone(),
            change: Some(StorageChange::Put {
                path: "existing".into(),
                expected: before,
                content,
            }),
            evidence: evidence.clone(),
        };
        let attempted = if let Some(queue) = &queue {
            queue.submit(config.request()).await?;
            let claim = queue
                .claim(
                    config.epoch,
                    "fixture-original-worker",
                    &["update_entity".into()],
                )
                .await?
                .ok_or("Job claim missing")?;
            let attempted = coordinator.execute_job(&claim, work, &verifier).await;
            active_claim = Some(claim);
            attempted
        } else {
            coordinator.execute(config.request(), work, &verifier).await
        };
        if action == "capacity" {
            if !matches!(
                attempted,
                Err(openmis_coordination::coordinator::CoordinatorError::Busy)
            ) {
                return Err("Prepare capacity did not reject admission before effects".into());
            }
            evidence.report("capacity.json", &json!({"error":"capacity","status":429,"boundary":"coordinator-admission","limit":config.prepare_budget}))?;
            return Ok(());
        }
        attempted?
    } else if action == "recover" {
        if let Some(queue) = &queue {
            queue.reclaim_fenced(config.epoch).await?;
            let claim = queue
                .claim_recovery(
                    config.epoch,
                    "fixture-recovery-worker",
                    &["update_entity".into()],
                )
                .await?
                .ok_or("Recovery claim missing")?;
            if claim.request().is_ok() {
                return Err("Recovery exposed fresh business input".into());
            }
            active_claim = Some(claim);
        }
        let databases = config
            .databases
            .iter()
            .map(|d| PgRecoverySettings {
                resource: d.resource.clone(),
                database_url: d.connection.url.clone(),
                database: d.connection.database.clone(),
                role: d.connection.role.clone(),
                system_identifier: d.system_identifier.clone(),
                max_connections: 4,
                statement_timeout_seconds: 5,
            })
            .collect();
        let recovery = Recovery::open(
            store.clone(),
            config.epoch,
            databases,
            storage,
            2,
            Some(observer),
        )
        .await?;
        recovery
            .recover(
                config
                    .operation_id
                    .as_deref()
                    .ok_or("Missing recovery operation ID")?,
                &verifier,
            )
            .await?
    } else {
        return Err("Unknown fixture worker action".into());
    };
    let operation = match result {
        Execution::Resolved(proof) => publication(store.clone())?.publish(proof).await?,
        Execution::Replay(operation) => *operation,
        Execution::Pending { error, .. } => {
            evidence.report("recovery-failure.json", &json!({"error":error.to_string()}))?;
            return Err(error.into());
        }
    };
    if let (Some(queue), Some(claim)) = (&queue, &active_claim) {
        queue.finish(claim).await?;
    }
    evidence.event("completion-published", Some(&operation.id), None)?;
    if action == "mutate"
        && matches!(
            config.fault.as_deref(),
            Some("after-completion" | "after-response-loss" | "idempotency-replicas-and-pruning")
        )
    {
        evidence.pause(config.fault.as_deref().unwrap(), &operation.id)?;
    }
    evidence.report(&format!("{action}.json"),&json!({"operation_id":operation.id,"state":operation.state.as_str(),"allocated_ids":operation.allocated_ids}))?;
    store.close().await;
    Ok(())
}
