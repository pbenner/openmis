//! Entry boundary for standalone deployments. Reject an unbound target before serving.
use crate::config::{ProcessRole, Standalone};
use openmis_coordination::bootstrap::{self, Binding, Store};
use std::{fs, path::Path};

fn local(root: &Path) -> Result<Option<Binding>, &'static str> {
    let path = root.join("installation.json");
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= 16384 => {
            serde_json::from_slice(&fs::read(path).map_err(|_| "unreadable_binding")?)
                .map(Some)
                .map_err(|_| "invalid_local_binding")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err("invalid_local_binding"),
    }
}
use crate::{
    config::SecretUrl,
    http::{self, ServiceState},
};
use openmis_coordination::{
    bootstrap::{Ready, Setup, Targets},
    control::DatabaseConfig,
};
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
};

fn database(url: &SecretUrl, limit: u32) -> Result<DatabaseConfig, &'static str> {
    DatabaseConfig::new(
        url.expose().to_owned(),
        url.database().into(),
        url.role().to_owned(),
        limit,
    )
    .map_err(|_| "invalid_control_settings")
}

fn bind_local(root: &Path, b: &Binding) -> Result<(), &'static str> {
    if let Some(saved) = local(root)? {
        return if &saved == b {
            Ok(())
        } else {
            Err("installation_id_mismatch")
        };
    }
    let target = root.join("installation.json");
    let tmp = root.join(format!(".installation.{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| "binding_create_failed")?;
    let mut write = || -> std::io::Result<()> {
        f.write_all(&serde_json::to_vec(b)?)?;
        f.sync_all()?;
        // Link without replacement so simultaneous publishers cannot overwrite a binding.
        match fs::hard_link(&tmp, &target) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
        fs::File::open(root)?.sync_all()
    };
    let result = write();
    fs::remove_file(tmp).map_err(|_| "binding_cleanup_failed")?;
    result.map_err(|_| "binding_write_failed")?;
    if local(root)?.as_ref() != Some(b) {
        return Err("installation_id_mismatch");
    }
    Ok(())
}

async fn startup(role: ProcessRole, c: &mut Standalone) -> Result<Ready, &'static str> {
    let saved = local(&c.roots[0])?;
    if let (Some(b), Some(pin)) = (&saved, &c.expected)
        && b.installation_id != *pin
    {
        return Err("installation_id_mismatch");
    }
    let targets = Targets {
        reader: c.reader.options(),
        control: database(&c.control.url, c.control.max_connections)?,
    };
    let control = bootstrap::inspect(&c.control.url.options(), true)
        .await
        .map_err(|e| e.0)?;
    let research = bootstrap::inspect(&targets.reader, false)
        .await
        .map_err(|e| e.0)?;
    if let (Store::Ready(a), Store::Ready(b)) = (&control, &research) {
        if a != b
            || saved.as_ref().is_some_and(|s| s != a)
            || c.expected.as_ref().is_some_and(|s| s != &a.installation_id)
        {
            return Err("installation_id_mismatch");
        }
        if saved.is_none() && c.expected.is_none() {
            return Err("expected_installation_id_required");
        }
        return targets.attach(a).await.map_err(|e| e.0);
    }
    if saved.is_some() || c.expected.is_some() {
        return Err("restore_required");
    }
    if role == ProcessRole::Worker {
        return Err("not_ready");
    }
    if c.setup.is_none()
        && (matches!(control, Store::Unmarked) || matches!(research, Store::Unmarked))
    {
        return Err("unexpected_store");
    }
    let s = c.setup.take().ok_or("setup_credentials_required")?;
    let setup = Setup {
        enrollment: mapping(c),
        maintenance: s.maintenance.options(),
        control_owner: s
            .control_owner
            .as_ref()
            .map(|u| database(u, 1))
            .transpose()?,
        research_owner: s.research_owner.map(|o| o.options()),
    };
    targets.create(setup).await.map_err(|e| e.0)
}

use openmis_compatibility::standalone::access::{self, Enrollment};
use sqlx::{Connection, PgConnection, PgPool, postgres::PgPoolOptions};
use std::time::Duration;

fn mapping(c: &Standalone) -> Option<Enrollment> {
    c.admin.as_ref().map(|(provider, subject)| Enrollment {
        provider: provider.clone(),
        subject: subject.clone(),
        writer: c.writer_role.clone(),
    })
}

async fn lifetime(
    ready: &Ready,
    c: &Standalone,
    exclusive: bool,
) -> Result<PgConnection, &'static str> {
    let mut guard = PgConnection::connect_with(&c.control.url.options())
        .await
        .map_err(|_| "database_unreachable")?;
    let sql = if exclusive {
        "SELECT pg_try_advisory_lock(hashtextextended('openmis/services/'||$1::text,0))"
    } else {
        "SELECT pg_try_advisory_lock_shared(hashtextextended('openmis/services/'||$1::text,0))"
    };
    if !sqlx::query_scalar::<_, bool>(sql)
        .bind(&ready.binding.installation_id)
        .fetch_one(&mut guard)
        .await
        .map_err(|_| "service_lock_failed")?
    {
        return Err("services_active");
    }
    let current: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM openmis_control.standalone WHERE state='ready' AND binding=$1)",
    )
    .bind(serde_json::json!(ready.binding))
    .fetch_one(&mut guard)
    .await
    .map_err(|_| "installation_unavailable")?;
    if !current {
        return Err("installation_id_mismatch");
    }
    Ok(guard)
}
async fn monitor(mut guard: PgConnection) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if !matches!(
            tokio::time::timeout(Duration::from_secs(3), guard.ping()).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}
async fn enroll(
    c: &Standalone,
    ready: &Ready,
    guard: &mut PgConnection,
) -> Result<(), &'static str> {
    let mapping = mapping(c).ok_or("administrator_required")?;
    let owner = c
        .enrollment_owner
        .as_ref()
        .ok_or("research_owner_required")?;
    if owner.role() != ready.binding.research_owner {
        return Err("owner_target_mismatch");
    }
    let mut tx = guard
        .begin()
        .await
        .map_err(|_| "installation_unavailable")?;
    let allowed:bool=sqlx::query_scalar("SELECT NOT admission_open AND mode='read_only' AND active_family='openmis'
 AND NOT EXISTS(SELECT FROM openmis_control.writer_fence WHERE verified_at IS NULL)
 AND NOT EXISTS(SELECT FROM openmis_control.operation WHERE state NOT IN ('completed','failed','cancelled'))
 AND NOT EXISTS(SELECT FROM openmis_control.job WHERE state NOT IN ('completed','rejected'))
 FROM openmis_control.installation WHERE id=$1 AND epoch=$2 FOR UPDATE").bind(&ready.installation.id).bind(ready.installation.epoch).fetch_one(&mut *tx).await.map_err(|_|"installation_unavailable")?;
    if !allowed {
        return Err("offline_enrollment_blocked");
    }
    let mut conn = PgConnection::connect_with(&owner.options())
        .await
        .map_err(|_| "research_owner_required")?;
    access::enroll(
        &mut conn,
        &serde_json::json!(ready.binding),
        &mapping,
        false,
    )
    .await
    .map_err(|_| "enrollment_refused")?;
    tx.commit().await.map_err(|_| "installation_unavailable")?;
    println!(
        "Administrator enrolled. Writer configured = {}",
        mapping.writer.is_some()
    );
    Ok(())
}

pub async fn run(role: ProcessRole, mut c: Standalone) -> Result<(), &'static str> {
    let assets = if role == ProcessRole::Serve {
        c.assets
            .as_ref()
            .map(|p| http::assets::AssetBundle::load(p))
            .transpose()?
    } else {
        None
    };
    let registry = if role == ProcessRole::Serve
        && let Some(auth) = c.providers.take()
    {
        Some(
            crate::auth::settings::ProviderRegistry::connect(auth)
                .await
                .map_err(|_| "provider_unavailable")?,
        )
    } else {
        None
    };
    let ready = startup(role, &mut c).await?;
    let mut guard = lifetime(&ready, &c, role == ProcessRole::Enroll).await?;
    if role == ProcessRole::Enroll {
        return enroll(&c, &ready, &mut guard).await;
    }
    let pool = PgPoolOptions::new()
        .max_connections(c.worker.max_connections)
        .connect_with(c.reader.options())
        .await
        .map_err(|_| "database_unreachable")?;
    if let Some(expected) = mapping(&c) {
        let mut conn = pool.acquire().await.map_err(|_| "database_unreachable")?;
        let actual = access::stored(&mut conn)
            .await
            .map_err(|_| "enrollment_unavailable")?
            .ok_or("enrollment_required")?;
        if actual != expected {
            return Err("enrollment_mismatch");
        }
    }
    tokio::select! {
    _=monitor(guard)=>Err("service_lock_lost"),
    result=serve(role,c,ready,pool,registry,assets)=>result,
    }
}
async fn serve(
    role: ProcessRole,
    c: Standalone,
    ready: Ready,
    pool: PgPool,
    registry: Option<crate::auth::settings::ProviderRegistry>,
    assets: Option<http::assets::AssetBundle>,
) -> Result<(), &'static str> {
    if role == ProcessRole::Serve {
        for root in &c.roots {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(root)
                .map_err(|_| "owned_directory_unavailable")?;
            crate::config::paths::standalone_root(root, "storage").map_err(|_| "unsafe_root")?;
        }
        bind_local(&c.roots[0], &ready.binding)?;
    }
    super::tracing_at(c.roots.get(4).map(|p| p.as_path()))?;
    if role == ProcessRole::Worker {
        if c.writes {
            return writer(&c, &ready, pool).await;
        }
        tracing::info!(target:"openmis_server",mode="standalone","worker_started");
        super::shutdown().await;
    } else {
        let mut state = ServiceState::new(ready.installation.clone(), c.http.clone())?;
        ServiceState::attach_control(&mut state, ready.control.clone())?;
        if let Some(assets) = assets {
            ServiceState::attach_assets(&mut state, assets, c.bootstrap.clone())?;
        }
        if let Some(registry) = registry {
            let service = std::sync::Arc::get_mut(&mut state).ok_or("http_state_already_shared")?;
            service.authentication = Some(std::sync::Arc::new(registry));
            service.identities = Some(crate::auth::Directory::Standalone(pool.clone()));
            service.standalone = Some(crate::services::records::StandaloneRecords {
                pool,
                publication: publication(&ready)?,
                control: ready.control.clone(),
            });
            if c.writes {
                service.mutation_queue = Some(queue(&c, &ready)?)
            }
        }
        let listener = tokio::net::TcpListener::bind(c.http.bind)
            .await
            .map_err(|_| "listen_address_unavailable")?;
        let address = listener
            .local_addr()
            .map_err(|_| "listen_address_unavailable")?;
        tracing::info!(target:"openmis_server",%address,mode="standalone","server_started");
        axum::serve(listener, http::app(state))
            .with_graceful_shutdown(super::shutdown())
            .await
            .map_err(|_| "http_service_failed")?;
    }
    ready.control.close().await;
    Ok(())
}

use openmis_coordination::{
    jobs::{JobLimits, JobQueue},
    publication::{Publication, ReadLimits},
};

fn queue(c: &Standalone, r: &Ready) -> Result<JobQueue, &'static str> {
    JobQueue::new(
        r.control.clone(),
        JobLimits {
            max_pending: c.worker.max_pending_jobs,
            max_running: c.worker.max_running_jobs,
            max_request_bytes: u32::try_from(c.http.max_request_bytes)
                .map_err(|_| "invalid_request_limit")?,
            lease_seconds: c.worker.lease_seconds,
        },
    )
    .map_err(|_| "invalid_queue_settings")
}
fn publication(r: &Ready) -> Result<Publication, &'static str> {
    Publication::new(
        r.control.clone(),
        ReadLimits {
            max_resources: 16,
            max_response_bytes: 8 * 1024 * 1024,
            max_active_reads: 64,
            max_wait: Duration::from_secs(2),
            poll_interval: Duration::from_millis(25),
            deadline: Duration::from_secs(5),
        },
    )
    .map_err(|_| "invalid_publication_settings")
}
async fn writer(c: &Standalone, r: &Ready, pool: PgPool) -> Result<(), &'static str> {
    use crate::{
        services::standalone::{Dispatcher, RESOURCE, SpaceVerifier},
        worker::{Worker, WorkerLimits, WorkerMode},
    };
    use openmis_coordination::{
        coordinator::{Coordinator, CoordinatorLimits},
        operation::OperationLimits,
        participant::{PgInventory, PgParticipantSettings},
        storage_participant::StorageInventory,
    };
    let w = &c.worker;
    let url = w.mutation_url.as_ref().ok_or("writer_required")?;
    let epoch = r.installation.epoch;
    let mut probe = PgConnection::connect_with(&url.options())
        .await
        .map_err(|_| "writer_unreachable")?;
    let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM openmis_research.enrollment JOIN openmis_research.administrator USING(identity_id) WHERE writer_role=current_user)
 AND EXISTS(SELECT FROM openmis_research.identity WHERE state='ready' AND binding=$1)
 AND has_table_privilege('openmis_research.space','INSERT')
 AND NOT has_schema_privilege('openmis_research','CREATE')
 AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='openmis_research'::regnamespace AND relkind='r'
 AND (has_table_privilege(oid,'UPDATE,DELETE,TRUNCATE') OR (relname<>'space' AND has_table_privilege(oid,'INSERT'))))").bind(serde_json::json!(r.binding)).fetch_one(&mut probe).await.map_err(|_|"invalid_writer_grants")?;
    if !valid
        || !access::restricted(&mut probe, url.role())
            .await
            .map_err(|_| "invalid_writer_grants")?
    {
        return Err("invalid_writer_grants");
    }
    probe.close().await.map_err(|_| "writer_unreachable")?;
    let pg = PgInventory::connect(vec![PgParticipantSettings {
        resource: RESOURCE.into(),
        database_url: url.expose().into(),
        database: r.binding.research.clone(),
        role: url.role().into(),
        system_identifier: r.binding.cluster.clone(),
        prepare_budget: w.max_running_jobs,
        max_connections: w.max_connections,
        statement_timeout_seconds: w.max_job_seconds.min(3600),
    }])
    .await
    .map_err(|_| "invalid_writer_inventory_or_capacity")?;
    pg.get(RESOURCE)
        .ok_or("missing_participant")?
        .admission()
        .await
        .map_err(|_| "invalid_writer_capacity")?;
    let storage = StorageInventory::open(r.control.clone(), vec![], None)
        .await
        .map_err(|_| "invalid_storage_inventory")?;
    let jobs = queue(c, r)?;
    let identity = jobs
        .new_worker_identity()
        .await
        .map_err(|_| "worker_identity_unavailable")?;
    let limits = CoordinatorLimits {
        max_active: w.max_concurrent_jobs,
        max_result_bytes: 8 * 1024 * 1024,
        operations: OperationLimits {
            max_pending: w.max_pending_jobs,
            max_targets: 16,
            max_request_bytes: c.http.max_request_bytes as u32,
        },
    };
    r.control
        .enable_standalone(&r.installation)
        .await
        .map_err(|_| "writer_blocked")?;
    let coordinator = Coordinator::open(r.control.clone(), epoch, pg, storage, limits, None)
        .await
        .map_err(|_| "coordinator_unavailable")?;
    let dispatcher = Dispatcher {
        coordinator,
        verifier: SpaceVerifier(pool),
        store: r.control.clone(),
        publication: publication(r)?,
        kinds: ["create_entity".into()],
    };
    let worker = Worker::new(
        jobs,
        identity,
        WorkerMode::Dispatch(epoch),
        WorkerLimits {
            max_concurrent: w.max_concurrent_jobs,
            poll_interval: Duration::from_millis(w.poll_interval_ms.into()),
            heartbeat_interval: Duration::from_secs(w.heartbeat_interval_seconds.into()),
            job_deadline: Duration::from_secs(w.max_job_seconds.into()),
            shutdown_grace: Duration::from_secs(w.shutdown_grace_seconds.into()),
        },
        std::sync::Arc::new(dispatcher),
    )
    .map_err(|_| "invalid_worker_settings")?;
    let registration = r
        .control
        .register_worker(
            &r.installation,
            &database(&c.control.url, 1)?,
            url.role(),
            w.max_running_jobs,
        )
        .await
        .map_err(|_| "worker_registration_failed")?;
    tracing::info!(target:"openmis_server",mode="standalone",epoch,"worker_started");
    tokio::select! {
    _=monitor(registration)=>Err("worker_registration_lost"),
    result=worker.run(super::shutdown())=>result.map_err(|_|"worker_stopped")
    }
}
