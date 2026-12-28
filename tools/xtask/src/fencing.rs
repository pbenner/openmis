//! Explicit local installation controller; never a remote-command application API.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig},
    fencing::{
        ContainerFenceSettings, DatabaseFenceSettings, DatabaseTarget, FenceInventory,
        StorageFenceRoots, WorkerKind, WorkerTarget, fence_database, retire_container,
        verify_generation,
    },
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Seek, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connection {
    pub(super) url_file: PathBuf,
    pub(super) database: String,
    pub(super) role: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Database {
    pub(super) resource: String,
    pub(super) connection: Connection,
    pub(super) system_identifier: String,
    pub(super) retired_roles: Vec<String>,
    pub(super) recovery_role: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Worker {
    pub(super) resource: String,
    pub(super) container_id: String,
    pub(super) kind: WorkerKind,
    pub(super) writable_roots: Vec<PathBuf>,
    pub(super) readonly_files: Vec<PathBuf>,
    #[serde(default)]
    pub(super) storage: Option<StorageFenceRoots>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub(super) installation: String,
    pub(super) epoch: i64,
    pub(super) control: Connection,
    pub(super) databases: Vec<Database>,
    pub(super) workers: Vec<Worker>,
    pub(super) engine: Vec<String>,
    pub(super) engine_environment: BTreeMap<String, String>,
    pub(super) timeout_seconds: u32,
    pub(super) report: PathBuf,
}
pub(super) fn path(base: &Path, value: &Path) -> Result<PathBuf, String> {
    let path = if value.is_absolute() {
        value.to_owned()
    } else {
        base.join(value)
    };
    path.canonicalize()
        .map_err(|_| "Configured input path is missing or inaccessible".into())
}
pub(super) fn private_text(path: &Path, limit: u64) -> Result<String, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| "Private configuration input is unavailable")?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 || metadata.len() > limit {
        return Err(
            "Private input must be a bounded regular file with mode 0600 or stricter".into(),
        );
    }
    let mut value = String::new();
    fs::File::open(path)
        .map_err(|_| "Cannot open private input")?
        .take(limit + 1)
        .read_to_string(&mut value)
        .map_err(|_| "Cannot read private input")?;
    if value.len() as u64 > limit {
        return Err("Private input exceeds its size limit".into());
    }
    Ok(value)
}
pub(super) fn connection(base: &Path, value: &Connection) -> Result<DatabaseConfig, String> {
    DatabaseConfig::new(
        private_text(&path(base, &value.url_file)?, 16384)?
            .trim()
            .to_owned(),
        value.database.clone(),
        value.role.clone(),
        4,
    )
    .map_err(|e| e.to_string())
}
pub fn run(selected: &Path) -> Result<(), String> {
    if !selected.is_absolute() {
        return Err("--config must be an absolute operator configuration path".into());
    }
    let selected = selected
        .canonicalize()
        .map_err(|_| "Operator configuration is unavailable")?;
    let base = selected
        .parent()
        .ok_or("Operator configuration has no parent directory")?;
    let config: Config = serde_json::from_str(&private_text(&selected, 1_048_576)?)
        .map_err(|_| "Operator configuration has invalid JSON or unexpected fields")?;
    if config.engine.is_empty() || !(1..=60).contains(&config.timeout_seconds) {
        return Err("Explicit engine and bounded timeout are required".into());
    }
    let (control, inventory, input) = prepare(&config, base)?;
    let databases = input.databases;
    let workers = input.workers;
    let report_path = if config.report.is_absolute() {
        config.report.clone()
    } else {
        base.join(&config.report)
    };
    let mut report = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(report_path)
        .map_err(|_| "Report must be a new writable file; existing evidence is preserved")?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start installation controller runtime")?;
    let mut events = Vec::new();
    let result: Result<i64, String> = runtime.block_on(async {
        let store = ControlStore::connect(control)
            .await
            .map_err(|e| e.to_string())?;
        let current = store
            .installation()
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Installation is not registered")?;
        if current.id != config.installation {
            return Err("Configured installation identity does not match the control store".into());
        }
        let guard = store
            .begin_fence(config.epoch, inventory)
            .await
            .map_err(|e| e.to_string())?;
        // Retiring processes first prevents a live old resolver racing the database
        // inventory. Their prepared transactions survive process/network retirement.
        let generation = verify_generation(
            workers.first().ok_or("No worker inventory configured")?,
            &workers
                .iter()
                .map(|w| w.container_id.clone())
                .collect::<Vec<_>>(),
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut process_proofs = Vec::new();
        for worker in workers {
            let storage_worker = worker.kind == WorkerKind::Storage;
            process_proofs.push(retire_container(worker).await.map_err(|e| e.to_string())?);
            let kinds = if storage_worker {
                &[
                    "storage-process-stopped",
                    "storage-write-access-removed",
                    "network-access-denied",
                ][..]
            } else {
                &["mutation-process-stopped", "network-access-denied"][..]
            };
            for kind in kinds {
                events.push(json!({"kind":kind,"source":"verified-container-retirement"}));
            }
        }
        let mut database_proofs = Vec::new();
        for database in databases {
            database_proofs.push(fence_database(database).await.map_err(|e| e.to_string())?);
            for kind in [
                "old-logins-disabled",
                "set-role-paths-removed",
                "old-sessions-terminated",
            ] {
                events.push(json!({"kind":kind,"source":"verified-database-fence"}));
            }
        }
        events.push(json!({"kind":"all-participants-verified","source":"physical-driver-proofs"}));
        let recovery = guard
            .finish(database_proofs, process_proofs, generation)
            .await
            .map_err(|e| e.to_string())?;
        events.push(json!({"kind":"ownership-transferred","epoch":recovery.epoch()}));
        store.close().await;
        Ok(recovery.epoch())
    });
    let evidence = match &result {
        Ok(epoch) => {
            json!({"installation":config.installation,"old_epoch":config.epoch,"recovery_epoch":epoch,"status":"fenced","write_admission":"blocked","events":events})
        }
        Err(error) => {
            json!({"installation":config.installation,"old_epoch":config.epoch,"status":"incomplete","error":error,"events":events})
        }
    };
    report
        .rewind()
        .map_err(|_| "Cannot write controller report")?;
    report
        .write_all(
            &serde_json::to_vec_pretty(&evidence).map_err(|_| "Cannot encode controller report")?,
        )
        .map_err(|_| "Cannot write controller report")?;
    report
        .sync_all()
        .map_err(|_| "Cannot persist controller report")?;
    let epoch = result?;
    println!("Generation retired; recovery epoch {epoch}. Mutation admission remains blocked.");
    Ok(())
}

pub(super) fn prepare(
    config: &Config,
    base: &Path,
) -> Result<
    (
        DatabaseConfig,
        FenceInventory,
        openmis_coordination::handover::OperatorInputs,
    ),
    String,
> {
    if config.engine.is_empty() || !(1..=60).contains(&config.timeout_seconds) {
        return Err("Explicit engine and bounded timeout are required".into());
    }
    let mut engine = config.engine.clone();
    engine[0] = path(base, Path::new(&engine[0]))?
        .to_str()
        .ok_or("Engine path must be UTF-8")?
        .to_owned();
    let control = connection(base, &config.control)?;
    let mut databases = Vec::new();
    let mut database_targets = Vec::new();
    for db in &config.databases {
        database_targets.push(DatabaseTarget {
            resource: db.resource.clone(),
            database: db.connection.database.clone(),
            system_identifier: db.system_identifier.clone(),
            retired_roles: db.retired_roles.clone(),
            recovery_role: db.recovery_role.clone(),
        });
        databases.push(DatabaseFenceSettings {
            resource: db.resource.clone(),
            database_url: private_text(&path(base, &db.connection.url_file)?, 16384)?
                .trim()
                .to_owned(),
            database: db.connection.database.clone(),
            system_identifier: db.system_identifier.clone(),
            operator_role: db.connection.role.clone(),
            retired_roles: db.retired_roles.clone(),
            recovery_role: db.recovery_role.clone(),
            timeout_seconds: config.timeout_seconds,
        });
    }
    let mut workers = Vec::new();
    let mut worker_targets = Vec::new();
    for worker in &config.workers {
        let roots: Vec<_> = worker
            .writable_roots
            .iter()
            .map(|p| path(base, p))
            .collect::<Result<_, _>>()?;
        let files: Vec<_> = worker
            .readonly_files
            .iter()
            .map(|p| path(base, p))
            .collect::<Result<_, _>>()?;
        worker_targets.push(WorkerTarget {
            resource: worker.resource.clone(),
            container_id: worker.container_id.clone(),
            kind: worker.kind,
            writable_roots: roots.clone(),
            storage: worker
                .storage
                .as_ref()
                .map(|s| {
                    Ok::<_, String>(StorageFenceRoots {
                        native: path(base, &s.native)?,
                        state: path(base, &s.state)?,
                        staging: path(base, &s.staging)?,
                    })
                })
                .transpose()?,
        });
        workers.push(ContainerFenceSettings {
            engine: engine.clone(),
            environment: config.engine_environment.clone(),
            container_id: worker.container_id.clone(),
            installation: config.installation.clone(),
            epoch: config.epoch,
            kind: worker.kind,
            writable_roots: roots,
            readonly_files: files,
            timeout_seconds: config.timeout_seconds,
        });
    }
    Ok((
        control,
        FenceInventory {
            databases: database_targets,
            workers: worker_targets,
        },
        openmis_coordination::handover::OperatorInputs { databases, workers },
    ))
}
