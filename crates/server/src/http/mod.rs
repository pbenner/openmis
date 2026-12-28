//! HTTP assembly, bounded admission and safe transport errors. Domain decisions belong
//! to injected services. No request header is itself evidence of an authenticated user.
pub mod assets;
mod auth;
mod compatibility;
mod dataset_files;
mod definitions;
mod entities;
mod history;
mod mutations;
mod native;
pub mod operations;
mod relations;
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
    next_trace: AtomicU64,
    pub(crate) authentication: Option<Arc<crate::auth::settings::ProviderRegistry>>,
    pub(crate) identities: Option<openmis_compatibility::openbis_7_0::access::AccessDirectory>,
    operation_visibility: Option<Arc<dyn operations::OperationVisibility>>,
    records: Option<Arc<crate::services::records::RecordServices>>,
    compatibility: Option<Arc<crate::services::compatibility::CompatibilityServices>>,
    dataset_files: Option<Arc<crate::services::dataset_files::DatasetFileServices>>,
    definitions: Option<Arc<crate::services::definitions::DefinitionServices>>,
    mutation_queue: Option<openmis_coordination::jobs::JobQueue>,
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
            settings,
            next_trace: AtomicU64::new(1),
            authentication: None,
            identities: None,
            operation_visibility: None,
            records: None,
            definitions: None,
            dataset_files: None,
            compatibility: None,
            mutation_queue: None,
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
        records: crate::services::records::RecordServices,
    ) -> Result<(), &'static str> {
        let state = Arc::get_mut(state).ok_or("http_state_already_shared")?;
        let records = Arc::new(records);
        if state.operation_visibility.is_none() {
            state.operation_visibility = Some(records.clone());
        }
        state.records = Some(records);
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
        state.identities = Some(identities);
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
            write_mode: if self.mutation_queue.is_some()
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
            entity_kinds: if self.records.is_some() {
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
                        if self.operation_visibility.is_some() {
                            operations.push("cancel_operation".into());
                        }
                    }
                }
                operations
            },
            features: vec![],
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
        .route("/api/v1/capabilities", get(capabilities))
        .route("/api/v1/auth/providers", get(auth::providers))
        .route("/api/v1/auth/sessions", post(auth::create))
        .route("/api/v1/auth/sessions/complete", post(auth::complete))
        .route(
            "/api/v1/auth/session",
            get(auth::inspect).delete(auth::delete),
        )
        .route("/api/v1/auth/session/refresh", post(auth::refresh))
        .route("/api/v1/operations", get(operations::list))
        .route("/api/v1/operations/{id}", get(operations::get))
        .route("/api/v1/operations/{id}/cancel", post(operations::cancel))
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
            // Foundation routes use bounded request bodies. File streaming routes will
            // have a separate admission/stream budget when their adapters are implemented.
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
    if request.extensions().get::<VerifiedSession>().is_none()
        && let Err(error) = auth::authenticate(&state, request.headers(), false).await
    {
        return error.response(trace);
    }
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
    wire(&state.capabilities(&installation))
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
