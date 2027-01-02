//! HTTP assembly, bounded admission and safe transport errors. Domain decisions belong
//! to injected services. No request header is itself evidence of an authenticated user.
mod access;
pub mod assets;
mod auth;
mod catalog;
mod compatibility;
mod dataset_files;
mod definitions;
mod durable;
mod entities;
mod entity_files;
mod file_download;
mod file_mutations;
mod history;
mod models;
mod mutations;
mod native;
pub mod operations;
mod processes;
mod proposals;
mod relations;
mod search;
mod snapshots;
mod transfers;
use crate::config::HttpSettings;
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{MatchedPath, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use openmis_contracts::{Wire, dto::*, values::Presence};
use openmis_coordination::{
    control::ControlStore,
    installation::{ActiveFamily, Installation},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub struct ServiceState {
    installation: Installation,
    control: Option<ControlStore>,
    settings: HttpSettings,
    requests: Arc<Semaphore>,
    decoding: Arc<Semaphore>,
    next_trace: AtomicU64,
    pub(crate) authentication: Option<Arc<crate::auth::settings::ProviderRegistry>>,
    pub(crate) identities: Option<crate::auth::Directory>,
    operation_visibility: Option<Arc<dyn operations::OperationVisibility>>,
    pub(crate) standalone: Option<crate::services::records::StandaloneRecords>,
    records: Option<Arc<crate::services::records::RecordServices>>,
    access: Option<Arc<crate::services::access::AccessServices>>,
    access_queue: Option<openmis_coordination::jobs::JobQueue>,
    search: Option<Arc<crate::search::SearchServices>>,
    compatibility: Option<Arc<crate::services::compatibility::CompatibilityServices>>,
    dataset_files: Option<Arc<crate::services::dataset_files::DatasetFileServices>>,
    entity_files: Option<Arc<crate::services::entity_files::EntityFileServices>>,
    snapshots: Option<Arc<crate::services::snapshots::SnapshotServices>>,
    file_submissions: Option<Arc<crate::services::file_submissions::FileSubmissionServices>>,
    file_queue: Option<openmis_coordination::jobs::JobQueue>,
    transfers: Option<Arc<dyn crate::services::transfers::TransferApi>>,
    transfer_queue: Option<openmis_coordination::jobs::JobQueue>,
    definitions: Option<Arc<crate::services::definitions::DefinitionServices>>,
    guided_submissions: bool,
    pub(crate) mutation_queue: Option<openmis_coordination::jobs::JobQueue>,
    model_reads: Option<Arc<crate::services::model_reads::ModelReadServices>>,
    model_previews: Option<Arc<dyn crate::services::model_preview::PreviewApi>>,
    model_queue: Option<openmis_coordination::jobs::JobQueue>,
    processes: Option<Arc<dyn crate::services::processes::ProcessApi>>,
    proposals: Option<Arc<dyn crate::services::proposals::ProposalApi>>,
    assets: Option<assets::AssetBundle>,
    ui_bootstrap: crate::config::UiBootstrap,
}
impl ServiceState {
    pub fn new(
        installation: Installation,
        settings: HttpSettings,
    ) -> Result<Arc<Self>, &'static str> {
        if installation.epoch < 0
            || settings.active_requests == 0
            || settings.request_timeout_seconds == 0
        {
            return Err("invalid_http_state");
        }
        let state = Self {
            installation,
            control: None,
            requests: Arc::new(Semaphore::new(settings.active_requests)),
            decoding: Arc::new(Semaphore::new(settings.active_requests.min(4))),
            settings,
            next_trace: AtomicU64::new(1),
            authentication: None,
            identities: None,
            operation_visibility: None,
            standalone: None,
            records: None,
            access: None,
            access_queue: None,
            search: None,
            definitions: None,
            dataset_files: None,
            entity_files: None,
            snapshots: None,
            file_submissions: None,
            file_queue: None,
            transfers: None,
            transfer_queue: None,
            compatibility: None,
            guided_submissions: false,
            mutation_queue: None,
            model_reads: None,
            model_previews: None,
            model_queue: None,
            processes: None,
            proposals: None,
            assets: None,
            ui_bootstrap: crate::config::UiBootstrap::default(),
        };
        state
            .capabilities(&state.installation)
            .to_json()
            .map_err(|_| "invalid_installation_identity")?;
        Ok(Arc::new(state))
    }
    pub fn attach_control(
        state: &mut Arc<Self>,
        control: ControlStore,
    ) -> Result<(), &'static str> {
        Arc::get_mut(state)
            .ok_or("http_state_already_shared")?
            .control = Some(control);
        Ok(())
    }
    pub fn attach_assets(
        state: &mut Arc<Self>,
        assets: assets::AssetBundle,
        bootstrap: crate::config::UiBootstrap,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        state.assets = Some(assets);
        state.ui_bootstrap = bootstrap;
        Ok(())
    }
    pub fn attach_operation_visibility(
        state: &mut Arc<Self>,
        visibility: Arc<dyn operations::OperationVisibility>,
    ) -> Result<(), &'static str> {
        Arc::get_mut(state)
            .ok_or("http_state_already_shared")?
            .operation_visibility = Some(visibility);
        Ok(())
    }
    pub fn attach_records(
        state: &mut Arc<Self>,
        records: impl Into<Arc<crate::services::records::RecordServices>>,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        let records = records.into();
        if state.operation_visibility.is_none() {
            state.operation_visibility = Some(records.clone());
        }
        state.records = Some(records);
        Ok(())
    }
    pub fn attach_search(
        state: &mut Arc<Self>,
        service: crate::search::SearchServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() || state.records.is_none() {
            return Err("canonical_services_required");
        }
        state.search = Some(Arc::new(service));
        Ok(())
    }
    pub fn attach_access(
        state: &mut Arc<Self>,
        service: crate::services::access::AccessServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() || state.authentication.is_none() {
            return Err("authenticated_control_services_required");
        }
        state.access = Some(Arc::new(service));
        Ok(())
    }
    /// Trusted assembly after registering the matching AccessDispatcher.
    pub fn attach_access_queue(
        state: &mut Arc<Self>,
        queue: openmis_coordination::jobs::JobQueue,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.access.is_none() {
            return Err("access_services_required");
        }
        state.access_queue = Some(queue);
        Ok(())
    }
    pub fn attach_compatibility(
        state: &mut Arc<Self>,
        service: crate::services::compatibility::CompatibilityServices,
    ) -> Result<(), &'static str> {
        Arc::get_mut(state)
            .ok_or("http_state_already_shared")?
            .compatibility = Some(Arc::new(service));
        Ok(())
    }
    pub fn attach_dataset_files(
        state: &mut Arc<Self>,
        service: crate::services::dataset_files::DatasetFileServices,
    ) -> Result<(), &'static str> {
        Arc::get_mut(state)
            .ok_or("http_state_already_shared")?
            .dataset_files = Some(Arc::new(service));
        Ok(())
    }
    pub fn attach_entity_files(
        state: &mut Arc<Self>,
        service: crate::services::entity_files::EntityFileServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.entity_files = Some(Arc::new(service));
        Ok(())
    }
    pub fn attach_snapshots(
        state: &mut Arc<Self>,
        service: crate::services::snapshots::SnapshotServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.snapshots = Some(Arc::new(service));
        Ok(())
    }
    /// Trusted assembly after the matching FileMutationDispatcher is registered.
    pub fn attach_file_queue(
        state: &mut Arc<Self>,
        queue: openmis_coordination::jobs::JobQueue,
        service: crate::services::file_submissions::FileSubmissionServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none()
            || state.records.is_none()
            || state.operation_visibility.is_none()
        {
            return Err("canonical_services_required");
        }
        state.file_submissions = Some(Arc::new(service));
        state.file_queue = Some(queue);
        Ok(())
    }
    /// Attach only after registering the matching TransferDispatcher and storage services.
    pub fn attach_transfers(
        state: &mut Arc<Self>,
        service: Arc<dyn crate::services::transfers::TransferApi>,
        queue: openmis_coordination::jobs::JobQueue,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.transfers = Some(service);
        state.transfer_queue = Some(queue);
        Ok(())
    }
    pub fn attach_definitions(
        state: &mut Arc<Self>,
        definitions: crate::services::definitions::DefinitionServices,
    ) -> Result<(), &'static str> {
        Arc::get_mut(state)
            .ok_or("http_state_already_shared")?
            .definitions = Some(Arc::new(definitions));
        Ok(())
    }
    /// Trusted assembly only: attach after matching verified worker handlers are
    /// registered. The default executable keeps this absent until its profile gate.
    pub fn attach_mutation_queue(
        state: &mut Arc<Self>,
        queue: openmis_coordination::jobs::JobQueue,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.records.is_none() || state.operation_visibility.is_none() {
            return Err("native_services_required");
        }
        state.mutation_queue = Some(queue);
        Ok(())
    }
    pub fn attach_authentication(
        state: &mut Arc<Self>,
        registry: crate::auth::settings::ProviderRegistry,
        identities: openmis_compatibility::openbis_7_0::access::AccessDirectory,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.compatibility.is_none()
            && let Some(control) = &state.control
        {
            state.compatibility = Some(Arc::new(
                crate::services::compatibility::CompatibilityServices::new(
                    control.clone(),
                    identities.clone(),
                    vec![],
                    Duration::from_secs(state.settings.request_timeout_seconds.min(60)),
                    u32::try_from(state.settings.max_request_bytes.min(4_194_304))
                        .map_err(|_| "management_limit_invalid")?,
                )
                .map_err(|_| "management_settings_invalid")?,
            ));
        }
        state.authentication = Some(Arc::new(registry));
        state.identities = Some(crate::auth::Directory::Native(identities));
        Ok(())
    }
    pub fn attach_model_reads(
        state: &mut Arc<Self>,
        service: crate::services::model_reads::ModelReadServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.model_reads = Some(Arc::new(service));
        Ok(())
    }
    pub fn attach_model_previews(
        state: &mut Arc<Self>,
        service: Arc<dyn crate::services::model_preview::PreviewApi>,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.model_reads.is_none() {
            return Err("model_reads_required");
        }
        state.model_previews = Some(service);
        Ok(())
    }
    /// Trusted assembly only, after registering the verified model activation
    /// dispatcher. This does not bypass the worker's native profile gates.
    pub fn attach_model_queue(
        state: &mut Arc<Self>,
        queue: openmis_coordination::jobs::JobQueue,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.model_previews.is_none() {
            return Err("model_previews_required");
        }
        state.model_queue = Some(queue);
        Ok(())
    }
    pub fn attach_guided_submissions(
        state: &mut Arc<Self>,
        _support: crate::services::native::GuidedSubmissionSupport,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.mutation_queue.is_none()
            || state.processes.is_none()
            || state.model_reads.is_none()
            || state.records.is_none()
            || state.definitions.is_none()
        {
            return Err("guided_submission_services_required");
        }
        state.guided_submissions = true;
        Ok(())
    }
    pub fn attach_processes(
        state: &mut Arc<Self>,
        service: Arc<dyn crate::services::processes::ProcessApi>,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.processes = Some(service);
        Ok(())
    }
    pub fn attach_proposals(
        state: &mut Arc<Self>,
        service: Arc<dyn crate::services::proposals::ProposalApi>,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        if state.control.is_none() {
            return Err("control_store_required");
        }
        state.proposals = Some(service);
        Ok(())
    }
    fn capabilities(&self, installation: &Installation) -> Capabilities {
        Capabilities {
            compatibility_profiles: Presence::Present(
                self.compatibility
                    .as_ref()
                    .map(|s| s.profiles())
                    .unwrap_or_default(),
            ),
            api_version: "1".into(),
            server_version: env!("CARGO_PKG_VERSION").into(),
            installation_id: Id(installation.id.clone()),
            active_family: match installation.active_family {
                ActiveFamily::Openbis => CapabilitiesActiveFamily::Openbis,
                ActiveFamily::Openmis => CapabilitiesActiveFamily::Openmis,
                ActiveFamily::None => CapabilitiesActiveFamily::None,
            },
            write_mode: if (self.mutation_queue.is_some()
                || self.access_queue.is_some()
                || self.model_queue.is_some()
                || self.file_queue.is_some()
                || self.transfer_queue.is_some())
                && installation.active_family == ActiveFamily::Openmis
                && installation.mode == openmis_coordination::installation::WriteMode::Enabled
                && installation.admission_open
            {
                CapabilitiesWriteMode::Enabled
            } else if installation.mode == openmis_coordination::installation::WriteMode::Blocked {
                CapabilitiesWriteMode::Blocked
            } else {
                CapabilitiesWriteMode::ReadOnly
            },
            epoch: UnsignedString(installation.epoch.to_string()),
            entity_kinds: if self.standalone.is_some() {
                vec![EntityKind::Spaces]
            } else if self.records.is_some() {
                vec![
                    EntityKind::Spaces,
                    EntityKind::Projects,
                    EntityKind::Collections,
                    EntityKind::Objects,
                    EntityKind::Datasets,
                ]
            } else {
                vec![]
            },
            property_kinds: if self.records.is_some() {
                [
                    "text",
                    "multiline_text",
                    "integer",
                    "real",
                    "boolean",
                    "date",
                    "timestamp",
                    "hyperlink",
                    "xml",
                    "json",
                    "vocabulary",
                    "object",
                    "array",
                ]
                .map(str::to_owned)
                .into()
            } else {
                vec![]
            },
            operations: {
                let mut operations = vec![
                    "get_health".into(),
                    "get_capabilities".into(),
                    "list_auth_providers".into(),
                ];
                if self.authentication.is_some() {
                    if self.search.is_some() {
                        operations.push("search_entities".into());
                    }
                    if self.proposals.is_some() {
                        operations.extend(
                            [
                                "list_schema_proposals",
                                "create_schema_proposal",
                                "get_schema_proposal",
                                "update_schema_proposal",
                                "export_schema_review_package",
                                "check_schema_proposal_review",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.processes.is_some() {
                        operations.extend(
                            [
                                "list_processes",
                                "create_process",
                                "get_process",
                                "update_process",
                                "get_process_revision",
                                "publish_process",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.model_reads.is_some() {
                        operations.extend(
                            [
                                "list_schema_catalog",
                                "get_schema_release",
                                "list_models",
                                "get_model",
                                "export_model_bundle",
                                "list_model_applications",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.model_previews.is_some() {
                        operations
                            .extend(["preview_model", "get_model_preview"].map(str::to_owned));
                    }
                    if self.model_queue.is_some() {
                        operations.push("apply_model_preview".into());
                    }
                    if let Some(service) = &self.compatibility {
                        operations.extend(
                            [
                                "get_compatibility",
                                "create_handover",
                                "get_handover",
                                "update_handover",
                            ]
                            .map(str::to_owned),
                        );
                        if service.assessment_available() {
                            operations.push("create_compatibility_assessment".into());
                        }
                    }
                    if self.dataset_files.is_some() {
                        operations.extend(
                            ["list_dataset_files", "download_dataset_file"].map(str::to_owned),
                        );
                    }
                    if self.entity_files.is_some() {
                        operations.extend(
                            [
                                "list_entity_files",
                                "get_entity_file",
                                "download_entity_file",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.snapshots.is_some() {
                        operations.extend(
                            ["list_snapshots", "get_snapshot", "list_snapshot_entries"]
                                .map(str::to_owned),
                        );
                    }
                    if self.file_queue.is_some() && self.file_submissions.is_some() {
                        operations.extend(
                            openmis_coordination::file_mutations::OPERATIONS
                                .iter()
                                .map(|s| (*s).into()),
                        );
                    }
                    if self.transfers.is_some() && self.transfer_queue.is_some() {
                        operations.extend(
                            [
                                "create_transfer",
                                "get_transfer",
                                "cancel_transfer",
                                "list_transfer_chunks",
                                "put_transfer_chunk",
                                "finalize_transfer",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.definitions.is_some() {
                        operations.extend(
                            [
                                "list_entity_types",
                                "get_entity_type",
                                "list_property_definitions",
                                "get_property_definition",
                                "list_vocabularies",
                                "get_vocabulary",
                                "list_vocabulary_terms",
                            ]
                            .map(str::to_owned),
                        );
                    }
                    if self.access.is_some() {
                        operations.extend(
                            [
                                "list_identities",
                                "get_identity",
                                "list_groups",
                                "get_group",
                                "list_memberships",
                                "list_roles",
                                "list_grants",
                            ]
                            .map(str::to_owned),
                        );
                        if self.access_queue.is_some() {
                            operations.extend(
                                crate::services::access_mutations::OPERATIONS
                                    .iter()
                                    .map(|s| (*s).into()),
                            );
                        }
                    }
                    if self.records.is_some() {
                        operations.extend(
                            [
                                "list_entities",
                                "get_entity",
                                "list_relations",
                                "list_history",
                            ]
                            .map(str::to_owned),
                        );
                        if self.mutation_queue.is_some() {
                            operations.extend(
                                [
                                    "create_entity",
                                    "update_entity",
                                    "delete_entity",
                                    "restore_entity",
                                    "change_entity_lifecycle",
                                    "create_relation",
                                    "delete_relation",
                                ]
                                .map(str::to_owned),
                            );
                        }
                    }
                    operations.extend(
                        [
                            "create_session",
                            "complete_session",
                            "get_session",
                            "delete_session",
                            "refresh_session",
                        ]
                        .map(str::to_owned),
                    );
                    if self.control.is_some() {
                        operations.extend(["list_operations", "get_operation"].map(str::to_owned));
                        if self.operation_visibility.is_some()
                            || self.access.is_some()
                            || self.model_reads.is_some()
                            || self.processes.is_some()
                            || self.proposals.is_some()
                            || self.transfers.is_some()
                        {
                            operations.push("cancel_operation".into());
                        }
                    }
                }
                operations
            },
            features: if self.guided_submissions {
                vec!["process_submission_context/1".into()]
            } else {
                vec![]
            },
            search_index_state: CapabilitiesSearchIndexState::Unavailable,
            model_revision: Revision(String::new()),
            max_page_size: 200.into(),
            transfer_chunk_bytes: 8_388_608.into(),
        }
    }
}

#[derive(Clone)]
struct TraceId(String);
// Trusted test injection exercises capabilities without external services. Production
// always verifies persisted credentials and fresh native access.
#[derive(Clone)]
struct VerifiedSession;

pub fn app(state: Arc<ServiceState>) -> Router {
    Router::new()
        .route("/", get(assets::shell))
        .route("/login", get(assets::shell))
        .route("/login/callback", get(assets::shell))
        .route("/compatibility", get(assets::shell))
        .route("/handovers/{id}", get(assets::shell))
        .route("/operations", get(assets::shell))
        .route("/operations/{id}", get(assets::shell))
        .route("/schemata", get(assets::shell))
        .route("/schemata/{id}", get(assets::shell))
        .route("/schema-proposals", get(assets::shell))
        .route("/schema-proposals/new", get(assets::shell))
        .route("/schema-proposals/{id}", get(assets::shell))
        .route(
            "/schema-proposals/{id}/revisions/{revision}",
            get(assets::shell),
        )
        .route("/models", get(assets::shell))
        .route("/models/{id}", get(assets::shell))
        .route("/model-applications", get(assets::shell))
        .route("/model-previews/new", get(assets::shell))
        .route("/model-previews/{id}", get(assets::shell))
        .route("/workspace", get(assets::shell))
        .route("/access", get(assets::shell))
        .route("/records", get(assets::shell))
        .route("/transfers", get(assets::shell))
        .route("/transfers/{id}", get(assets::shell))
        .route("/records/{kind}/create", get(assets::shell))
        .route("/records/{kind}/id/{id}", get(assets::shell))
        .route("/records/{kind}/id/{id}/edit", get(assets::shell))
        .route("/processes", get(assets::shell))
        .route("/processes/new", get(assets::shell))
        .route("/processes/{id}", get(assets::shell))
        .route("/processes/{id}/revisions/{revision}", get(assets::shell))
        .route("/assets/{*path}", get(assets::file))
        .route("/ui-bootstrap.json", get(assets::bootstrap))
        .route("/api/v1/compatibility", get(compatibility::report))
        .route(
            "/api/v1/compatibility/assessments",
            post(compatibility::assess),
        )
        .route("/api/v1/handovers", post(compatibility::create))
        .route(
            "/api/v1/handovers/{handover_id}",
            get(compatibility::handover).patch(compatibility::update),
        )
        .route(
            "/api/v1/datasets/{dataset_id}/files",
            get(dataset_files::list),
        )
        .route(
            "/api/v1/datasets/{dataset_id}/files/{file_id}/content",
            get(dataset_files::download),
        )
        .route("/api/v1/health", get(health))
        .route(
            "/api/v1/entities/{kind}/{entity_id}/files",
            get(entity_files::list),
        )
        .route(
            "/api/v1/entity-files/directories",
            post(file_mutations::directory),
        )
        .route(
            "/api/v1/entity-files/{file_id}",
            get(entity_files::get)
                .patch(file_mutations::update)
                .delete(file_mutations::trash),
        )
        .route(
            "/api/v1/entity-files/{file_id}/move",
            post(file_mutations::move_file),
        )
        .route(
            "/api/v1/entity-files/{file_id}/copy",
            post(file_mutations::copy),
        )
        .route(
            "/api/v1/entity-files/{file_id}/restore",
            post(file_mutations::restore),
        )
        .route(
            "/api/v1/entity-files/{file_id}/trash",
            axum::routing::delete(file_mutations::purge),
        )
        .route(
            "/api/v1/entity-files/{file_id}/content",
            get(entity_files::download),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}/snapshots",
            get(snapshots::list).post(file_mutations::snapshot),
        )
        .route(
            "/api/v1/snapshots/{snapshot_id}",
            get(snapshots::get).delete(file_mutations::delete_snapshot),
        )
        .route(
            "/api/v1/snapshots/{snapshot_id}/entries",
            get(snapshots::entries),
        )
        .route("/api/v1/transfers", post(transfers::create))
        .route(
            "/api/v1/transfers/{transfer_id}",
            get(transfers::get).delete(transfers::cancel),
        )
        .route(
            "/api/v1/transfers/{transfer_id}/chunks",
            get(transfers::list),
        )
        .route(
            "/api/v1/transfers/{transfer_id}/chunks/{index}",
            axum::routing::put(transfers::put),
        )
        .route(
            "/api/v1/transfers/{transfer_id}/finalize",
            post(transfers::finalize),
        )
        .route("/api/v1/capabilities", get(capabilities))
        .route("/api/v1/auth/providers", get(auth::providers))
        .route("/api/v1/auth/sessions", post(auth::create))
        .route("/api/v1/auth/sessions/complete", post(auth::complete))
        .route(
            "/api/v1/auth/session",
            get(auth::inspect).delete(auth::delete),
        )
        .route("/api/v1/auth/session/refresh", post(auth::refresh))
        .route(
            "/api/v1/identities",
            get(access::list_identities).post(access::create_identity),
        )
        .route(
            "/api/v1/identities/{id}",
            get(access::get_identity)
                .patch(access::update_identity)
                .delete(access::delete_identity),
        )
        .route(
            "/api/v1/groups",
            get(access::list_groups).post(access::create_group),
        )
        .route(
            "/api/v1/groups/{id}",
            get(access::get_group)
                .patch(access::update_group)
                .delete(access::delete_group),
        )
        .route(
            "/api/v1/groups/{id}/memberships",
            get(access::list_memberships).post(access::create_membership),
        )
        .route(
            "/api/v1/memberships/{id}",
            axum::routing::delete(access::delete_membership),
        )
        .route("/api/v1/roles", get(access::list_roles))
        .route(
            "/api/v1/grants",
            get(access::list_grants).post(access::create_grant),
        )
        .route(
            "/api/v1/grants/{id}",
            axum::routing::delete(access::delete_grant),
        )
        .route("/api/v1/operations", get(operations::list))
        .route("/api/v1/operations/{id}", get(operations::get))
        .route("/api/v1/operations/{id}/cancel", post(operations::cancel))
        .route(
            "/api/v1/processes",
            get(processes::list).post(processes::create),
        )
        .route(
            "/api/v1/processes/{id}",
            get(processes::get).patch(processes::update),
        )
        .route(
            "/api/v1/processes/{id}/revisions/{revision}",
            get(processes::revision),
        )
        .route("/api/v1/processes/{id}/publish", post(processes::publish))
        .route(
            "/api/v1/schema-proposals",
            get(proposals::list).post(proposals::create),
        )
        .route(
            "/api/v1/schema-proposals/{id}",
            get(proposals::get).patch(proposals::update),
        )
        .route(
            "/api/v1/schema-proposals/{id}/review-package",
            get(proposals::package),
        )
        .route(
            "/api/v1/schema-proposals/{id}/review-checks",
            post(proposals::check),
        )
        .route("/api/v1/schema-catalog", get(catalog::list))
        .route("/api/v1/search", post(search::search))
        .route("/api/v1/schema-catalog/{id}", get(catalog::detail))
        .route("/api/v1/models", get(models::list))
        .route("/api/v1/models/{id}", get(models::detail))
        .route("/api/v1/models/{id}/bundle", get(models::bundle))
        .route("/api/v1/model-applications", get(models::applications))
        .route("/api/v1/model-previews", post(models::preview))
        .route("/api/v1/model-previews/{id}", get(models::get_preview))
        .route("/api/v1/model-previews/{id}/apply", post(models::apply))
        .route(
            "/api/v1/entities/{kind}",
            get(entities::list).post(entities::create),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}",
            get(entities::get)
                .patch(entities::update)
                .delete(entities::delete),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}/restore",
            post(entities::restore),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}/lifecycle",
            post(entities::lifecycle),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}/relations",
            get(relations::list),
        )
        .route(
            "/api/v1/entities/{kind}/{entity_id}/history",
            get(history::list),
        )
        .route("/api/v1/relations", post(relations::create))
        .route("/api/v1/types/{kind}", get(definitions::types))
        .route(
            "/api/v1/types/{kind}/{type_code}",
            get(definitions::entity_type),
        )
        .route("/api/v1/property-definitions", get(definitions::properties))
        .route(
            "/api/v1/property-definitions/{property_code}",
            get(definitions::property),
        )
        .route("/api/v1/vocabularies", get(definitions::vocabularies))
        .route(
            "/api/v1/vocabularies/{vocabulary_code}",
            get(definitions::vocabulary),
        )
        .route(
            "/api/v1/vocabularies/{vocabulary_code}/terms",
            get(definitions::terms),
        )
        .route(
            "/api/v1/relations/{relation_id}",
            axum::routing::delete(relations::delete),
        )
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            admission,
        ))
        .with_state(state)
}

async fn admission(
    State(state): State<Arc<ServiceState>>,
    mut request: Request,
    next: Next,
) -> Response {
    let trace = TraceId(format!(
        "{}-{}",
        std::process::id(),
        state.next_trace.fetch_add(1, Ordering::Relaxed)
    ));
    request.extensions_mut().insert(trace.clone());
    let _permit = match Arc::clone(&state.requests).try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return problem(
                StatusCode::TOO_MANY_REQUESTS,
                "request_capacity_exceeded",
                "Request capacity is exhausted.",
                &trace,
                true,
            );
        }
    };
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".into());
    let method = request.method().to_string();
    let start = Instant::now();
    let response = tokio::time::timeout(
        Duration::from_secs(state.settings.request_timeout_seconds),
        async {
            // The exact matched upload route owns a separate fixed chunk limit and
            // bounded streaming budget. Authenticate before polling its body.
            if method == "PUT" && route == "/api/v1/transfers/{transfer_id}/chunks/{index}" {
                return next.run(request).await;
            }
            if request
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|size| size > state.settings.max_request_bytes as u64)
            {
                return problem(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "request_too_large",
                    "Request exceeds the configured body limit.",
                    &trace,
                    false,
                );
            }
            let (parts, body) = request.into_parts();
            // JSON/control routes retain the configured aggregate body limit.
            let bytes = match to_bytes(body, state.settings.max_request_bytes).await {
                Ok(bytes) => bytes,
                Err(_) => {
                    return problem(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "request_too_large",
                        "Request body could not be read within the configured limit.",
                        &trace,
                        false,
                    );
                }
            };
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        },
    )
    .await
    .unwrap_or_else(|_| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "request_deadline_exceeded",
            "Request exceeded its deadline.",
            &trace,
            true,
        )
    });
    tracing::info!(target: "openmis_server", trace_id = %trace.0, route, method, status = response.status().as_u16(), elapsed_ms = start.elapsed().as_millis() as u64, "request_complete");
    response
}

async fn health() -> Response {
    wire(&Health {
        status: HealthStatus::Ok,
        version: env!("CARGO_PKG_VERSION").into(),
    })
}
async fn capabilities(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let authenticated = if request.extensions().get::<VerifiedSession>().is_none() {
        match auth::authenticate(&state, request.headers(), false).await {
            Ok(value) => Some(value),
            Err(error) => return error.response(trace),
        }
    } else {
        None
    };
    let installation = match &state.control {
        Some(store) => match store.installation().await {
            Ok(Some(installation)) if installation.epoch >= 0 => installation,
            _ => {
                return problem(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "installation_unavailable",
                    "Installation state is unavailable.",
                    trace,
                    true,
                );
            }
        },
        None => state.installation.clone(),
    };
    let mut value = state.capabilities(&installation);
    if let Some(records) = &state.standalone {
        value
            .operations
            .extend(["list_entities", "get_entity"].map(str::to_owned));
        if matches!(value.write_mode, CapabilitiesWriteMode::Enabled) {
            if records
                .control
                .standalone_admission(installation.epoch)
                .await
                .unwrap_or(false)
            {
                value.operations.push("create_entity".into());
            } else {
                value.write_mode = CapabilitiesWriteMode::ReadOnly;
            }
        }
    }
    if let Some(service) = &state.search {
        value.search_index_state = service.readiness().await;
    }
    if let (Some(service), Some(authenticated)) = (&state.model_previews, &authenticated)
        && installation.active_family == ActiveFamily::Openmis
        && openmis_domain::authorization::instance_administrator(
            &authenticated.access,
            authenticated.session.server_now,
        )
    {
        value.model_revision = match service
            .native_revision(&authenticated.identity.identity.id)
            .await
        {
            Ok(revision) => Revision(revision),
            Err(e) => return models::preview_error(e, trace),
        };
    }
    wire(&value)
}
async fn not_found(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    if request.method() == axum::http::Method::GET
        && state.assets.is_some()
        && request.uri().path() == state.ui_bootstrap.login_redirect_path
    {
        return assets::index(&state, &request);
    }
    problem(
        StatusCode::NOT_FOUND,
        "not_found",
        "The requested resource is unavailable.",
        request
            .extensions()
            .get::<TraceId>()
            .expect("admission trace"),
        false,
    )
}
async fn method_not_allowed(request: Request) -> Response {
    problem(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "The method is not supported for this resource.",
        request
            .extensions()
            .get::<TraceId>()
            .expect("admission trace"),
        false,
    )
}
fn wire<T: Wire>(value: &T) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        value.to_json().expect("validated server response"),
    )
        .into_response()
}
fn problem(
    status: StatusCode,
    code: &str,
    detail: &str,
    trace: &TraceId,
    retryable: bool,
) -> Response {
    let value = Problem {
        r#type: "about:blank".into(),
        title: status.canonical_reason().unwrap_or("Request failed").into(),
        status: status.as_u16().into(),
        detail: detail.into(),
        code: code.into(),
        trace_id: trace.0.clone(),
        field_errors: vec![],
        operation_id: Presence::Missing,
        current_revision: Presence::Missing,
        retryable: Presence::Present(retryable),
    };
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        value.to_json().expect("valid problem response"),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
