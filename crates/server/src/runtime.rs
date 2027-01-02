//! Service lifecycle. Only an explicitly selected standalone server may provision stores.
use crate::{
    config::{Config, ProcessRole},
    http::{self, ServiceState},
};
use openmis_coordination::control::{ControlStore, DatabaseConfig};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read},
    time::Duration,
};
use tracing_subscriber::{
    Layer, fmt::writer::BoxMakeWriter, layer::SubscriberExt, util::SubscriberInitExt,
};
mod search;
pub mod standalone;

pub fn tracing(config: &Config) -> Result<(), &'static str> {
    tracing_at(config.storage.log_root.as_deref())
}
fn tracing_at(root: Option<&std::path::Path>) -> Result<(), &'static str> {
    let writer = if let Some(root) = root {
        let file = fs::File::create_new(root.join(format!("openmis-{}.jsonl", std::process::id())))
            .map_err(|_| "log_file_unavailable")?;
        BoxMakeWriter::new(file)
    } else {
        BoxMakeWriter::new(io::stderr)
    };
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_writer(writer)
                .with_filter(tracing_subscriber::filter::filter_fn(|metadata| {
                    metadata.target().starts_with("openmis_")
                        && *metadata.level() <= tracing::Level::INFO
                })),
        )
        .try_init()
        .map_err(|_| "tracing_already_initialized")
}

fn manifest(config: &Config) -> Result<Value, &'static str> {
    let file = fs::File::open(&config.installation.manifest).map_err(|_| "manifest_unavailable")?;
    let mut text = String::new();
    file.take(4_194_305)
        .read_to_string(&mut text)
        .map_err(|_| "manifest_unreadable")?;
    if text.len() > 4_194_304 {
        return Err("manifest_too_large");
    }
    let value: Value = serde_json::from_str(&text).map_err(|_| "manifest_invalid_json")?;
    if config.installation.profile_id != "openbis-7.0.0"
        || value["release"] != "7.0.0"
        || value["release_bundle_sha256"]
            .as_str()
            .is_none_or(|digest| {
                digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            })
    {
        return Err("manifest_profile_mismatch");
    }
    Ok(value)
}

pub async fn run(role: ProcessRole, config: Config) -> Result<(), &'static str> {
    let manifest = manifest(&config)?;
    // Strict artifact validation runs before opening services. Large bundles use
    // a blocking worker, keeping the async executor responsive during startup.
    let catalog = if role == ProcessRole::Serve {
        match config.resources.catalog_root.clone() {
            Some(root) => Some(
                tokio::task::spawn_blocking(move || {
                    crate::catalog::load_distribution(
                        &root,
                        crate::catalog::CatalogMode::Production,
                    )
                })
                .await
                .map_err(|_| "catalog_loading_failed")?
                .map_err(|_| "catalog_distribution_rejected")?,
            ),
            None => None,
        }
    } else {
        None
    };
    let control_config = DatabaseConfig::new(
        config.control.url.expose().into(),
        config.control.database_name.clone(),
        config.control.url.role().into(),
        config.control.max_connections,
    )
    .map_err(|_| "invalid_control_settings")?;
    let control = tokio::time::timeout(
        Duration::from_secs(15),
        ControlStore::connect(control_config),
    )
    .await
    .map_err(|_| "control_startup_deadline")?
    .map_err(|_| "control_identity_or_connection_rejected")?;
    let installation = control
        .installation()
        .await
        .map_err(|_| "installation_unavailable")?
        .ok_or("installation_not_registered")?;
    for key in ["release", "release_bundle_sha256"] {
        if installation.release_manifest[key] != manifest[key] {
            return Err("installation_manifest_mismatch");
        }
    }
    if let Some(catalog) = catalog {
        catalog
            .install(&control)
            .await
            .map_err(|_| "catalog_registration_rejected")?;
    }
    let native = tokio::time::timeout(
        Duration::from_secs(15),
        openmis_compatibility::connection::read_pool(
            config.legacy.read_url.options(),
            config.legacy.max_connections,
            config.http.request_timeout_seconds,
        ),
    )
    .await
    .map_err(|_| "native_startup_deadline")?
    .map_err(|_| "native_reader_identity_or_privileges_rejected")?;
    let authentication = if let Some(auth) = config
        .auth_config
        .clone()
        .filter(|_| role == ProcessRole::Serve)
    {
        Some(
            crate::auth::settings::ProviderRegistry::connect(auth)
                .await
                .map_err(|_| "required_authentication_provider_unavailable")?,
        )
    } else {
        None
    };
    // The dispatcher exists, but native service handlers remain unregistered until
    // their compatibility gates pass. Idle mode never opens mutation credentials.
    if role == ProcessRole::Worker {
        tracing::info!(target: "openmis_server", mode="read_only", dispatch_enabled=false, "worker_started");
        let queue = openmis_coordination::jobs::JobQueue::new(
            control.clone(),
            openmis_coordination::jobs::JobLimits {
                max_pending: config.worker.max_pending_jobs,
                max_running: config.worker.max_running_jobs,
                max_request_bytes: u32::try_from(config.http.max_request_bytes)
                    .map_err(|_| "job_request_limit_invalid")?,
                lease_seconds: config.worker.lease_seconds,
            },
        )
        .map_err(|_| "job_queue_settings_invalid")?;
        let owner = queue
            .new_worker_identity()
            .await
            .map_err(|_| "worker_identity_unavailable")?;
        let worker = crate::worker::Worker::new(
            queue,
            owner,
            crate::worker::WorkerMode::Idle,
            crate::worker::WorkerLimits {
                max_concurrent: config.worker.max_concurrent_jobs,
                poll_interval: Duration::from_millis(u64::from(config.worker.poll_interval_ms)),
                heartbeat_interval: Duration::from_secs(u64::from(
                    config.worker.heartbeat_interval_seconds,
                )),
                job_deadline: Duration::from_secs(u64::from(config.worker.max_job_seconds)),
                shutdown_grace: Duration::from_secs(u64::from(
                    config.worker.shutdown_grace_seconds,
                )),
            },
            std::sync::Arc::new(crate::worker::NoHandlers),
        )
        .map_err(|_| "worker_settings_invalid")?;
        let index = search::worker(control.clone(), native.clone(), &config.search)?;
        let (stop_index, index_stopped) = tokio::sync::watch::channel(false);
        let index_task = tokio::spawn(search::run(
            index,
            config.search.poll_interval_ms,
            index_stopped,
        ));
        let result = worker
            .run(shutdown())
            .await
            .map_err(|_| "worker_dispatch_failed");
        let _ = stop_index.send(true);
        index_task
            .await
            .map_err(|_| "search_worker_stopped_unexpectedly")?;
        result?;
        control.close().await;
    } else {
        let assets = config
            .resources
            .static_assets_root
            .as_ref()
            .map(|root| http::assets::AssetBundle::load(root))
            .transpose()?;
        let listener = tokio::net::TcpListener::bind(config.http.bind)
            .await
            .map_err(|_| "listen_address_unavailable")?;
        let address = listener
            .local_addr()
            .map_err(|_| "listen_address_unavailable")?;
        let installation_id = installation.id.clone();
        let mut state = ServiceState::new(installation, config.http.clone())
            .map_err(|_| "invalid_installation_identity")?;
        ServiceState::attach_control(&mut state, control.clone())?;
        if let Some(assets) = assets {
            ServiceState::attach_assets(&mut state, assets, config.resources.bootstrap)?;
        }
        if let Some(registry) = authentication {
            let identities = openmis_compatibility::openbis_7_0::access::AccessDirectory::new(
                native.clone(),
                registry.config.project_authorization,
            );
            let deadline = Duration::from_secs(config.http.request_timeout_seconds.min(60));
            let publication = openmis_coordination::publication::Publication::new(
                control.clone(),
                openmis_coordination::publication::ReadLimits {
                    max_resources: 16_384,
                    max_response_bytes: 8 * 1024 * 1024,
                    max_active_reads: config.http.active_requests.min(4096),
                    max_wait: Duration::ZERO,
                    poll_interval: Duration::from_millis(10),
                    deadline,
                },
            )
            .map_err(|_| "canonical_publication_settings_invalid")?;
            let reads = openmis_compatibility::openbis_7_0::records::ReadSettings {
                max_page_size: 200,
                max_scan: 8192,
                max_native_bytes: 8 * 1024 * 1024,
                deadline,
            };
            let records = std::sync::Arc::new(
                crate::services::records::RecordServices::new(
                    native.clone(),
                    identities.clone(),
                    publication.clone(),
                    control.clone(),
                    reads,
                )
                .map_err(|_| "canonical_read_settings_invalid")?,
            );
            let index_reader = crate::search::projection::ProjectionReader::new(
                control.clone(),
                publication.clone(),
                identities.clone(),
                records.clone(),
                config.search.max_scan,
                config.search.max_response_bytes,
                Duration::from_secs(
                    config
                        .search
                        .deadline_seconds
                        .min(config.http.request_timeout_seconds),
                ),
            )
            .map_err(|_| "search_read_settings_invalid")?;
            let search_service =
                crate::search::SearchServices::new(control.clone(), installation_id, index_reader)
                    .map_err(|_| "search_service_settings_invalid")?;
            let definitions = crate::services::definitions::DefinitionServices::new(
                native.clone(),
                identities.clone(),
                publication,
                control.clone(),
                reads,
            )
            .map_err(|_| "definition_read_settings_invalid")?;
            let model_reads = crate::services::model_reads::ModelReadServices::new(
                control.clone(),
                identities.clone(),
                crate::review::authority::ReviewMode::Production,
                crate::services::model_reads::ModelReadSettings {
                    deadline,
                    max_concurrent: config.http.active_requests.min(4),
                    max_response_bytes: 64 * 1024 * 1024,
                },
            )
            .map_err(|_| "model_read_settings_invalid")?;
            ServiceState::attach_model_reads(&mut state, model_reads)?;
            ServiceState::attach_records(&mut state, records)?;
            ServiceState::attach_search(&mut state, search_service)?;
            ServiceState::attach_definitions(&mut state, definitions)?;
            ServiceState::attach_authentication(&mut state, registry, identities)?;
        }
        tracing::info!(target: "openmis_server", %address, mode="read_only", "server_started");
        axum::serve(listener, http::app(state))
            .with_graceful_shutdown(shutdown())
            .await
            .map_err(|_| "http_service_failed")?;
    }
    native.close().await;
    tracing::info!(target: "openmis_server", "service_stopped");
    Ok(())
}
async fn shutdown() {
    let mut terminate =
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(_) => {
                tracing::error!(target: "openmis_server", code="signal_registration_failed");
                return;
            }
        };
    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate.recv() => {} }
}
