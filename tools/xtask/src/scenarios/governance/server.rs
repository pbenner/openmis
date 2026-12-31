//! Actual HTTP service and packaged WASM, with controlled issued test sessions.
//! Tests forward browser HTTPS requests to this loopback service without replacing
//! application responses. Authentication protocol coverage remains a separate suite.
use super::{
    services::{Context, DEADLINE},
    settings::{Action, Settings},
};
use axum::{Json, Router, routing::get};
use openmis_coordination::sessions::SessionIssue;
use openmis_server::{
    auth::{
        sessions::{random_secret, token_digest},
        settings::{AuthConfig, ProviderRegistry},
    },
    config::{HttpSettings, UiBootstrap},
    http::{ServiceState, assets::AssetBundle},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};
fn private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Absolute fixture output required".into());
    }
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| "Fresh fixture output required")?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| "Cannot persist fixture output".into())
}
pub(super) async fn serve(settings: &Settings, base: &Path) -> Result<(), String> {
    let Action::Serve {
        bind,
        session_lifetime_seconds,
        session_users,
        background_projection,
        socket,
        origin,
        ui,
        catalogs,
        work_root,
        ready_file,
        pool_metrics_file,
        load_sessions,
    } = &settings.action
    else {
        return Err("Serve settings required".into());
    };
    if !bind.ip().is_loopback()
        || !(60..=86_400).contains(session_lifetime_seconds)
        || !work_root.is_absolute()
        || catalogs.is_empty()
        || catalogs.len() > 16
        || session_users.is_empty()
        || session_users.len() > 32
        || session_users
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != session_users.len()
    {
        return Err("Explicit loopback governance service bindings required".into());
    }
    if socket
        .as_ref()
        .is_some_and(|p| !p.is_absolute() || p.exists() || !p.starts_with(work_root))
    {
        return Err("Fresh private service socket required".into());
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(work_root)
        .map_err(|_| "Fresh private service work directory required")?;
    let store = settings.core.store(base).await?;
    for root in catalogs {
        let root = root.clone();
        let catalog = tokio::task::spawn_blocking(move || {
            openmis_server::catalog::load_distribution(
                &root,
                openmis_server::catalog::CatalogMode::Fixture,
            )
        })
        .await
        .map_err(|_| "Catalog loading failed")?
        .map_err(|_| "Catalog rejected")?;
        catalog
            .install(&store)
            .await
            .map_err(|_| "Catalog registration rejected")?;
    }
    let context = Context::open(&settings.core, base).await?;
    let provider = tokio::net::TcpListener::bind(std::net::SocketAddr::new(bind.ip(), 0))
        .await
        .map_err(|_| "Cannot bind controlled identity provider")?;
    let issuer = format!(
        "http://{}",
        provider
            .local_addr()
            .map_err(|_| "Provider address unavailable")?
    );
    let metadata = json!({"issuer":issuer,"authorization_endpoint":format!("{issuer}/authorize"),"token_endpoint":format!("{issuer}/token"),"jwks_uri":format!("{issuer}/keys"),"response_types_supported":["code"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["HS256"]});
    let provider_app = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(move || {
                let value = metadata.clone();
                async move { Json(value) }
            }),
        )
        .route("/keys", get(|| async { Json(json!({"keys":[]})) }));
    let provider_task = tokio::spawn(async move { axum::serve(provider, provider_app).await });
    let auth = json!({"origin":origin,"project_authorization":settings.core.project_authorization,"project_authorization_users":".*","providers":[{"id":"controlled-governance","label":"Controlled acceptance sessions","kind":"oidc","endpoint":issuer,"client_id":"governance-fixture","redirect_uri":format!("{origin}/login/callback"),"allow_loopback_plaintext":true}],"bindings":[{"provider_id":"controlled-governance","subject":"fixture_admin","native_user_name":"fixture_admin"},{"provider_id":"controlled-governance","subject":"fixture_observer","native_user_name":"fixture_observer"}]});
    let auth_file = work_root.join("authentication.toml");
    private(
        &auth_file,
        format!(
            "session_ttl_seconds = {session_lifetime_seconds}\n{}",
            toml::to_string(&auth).map_err(|_| "Cannot encode fixture authentication")?
        )
        .as_bytes(),
    )?;
    let selected_auth = settings
        .core
        .access_authentication
        .as_ref()
        .map(|path| crate::fencing::path(base, path))
        .transpose()?;
    let identity_peer = if settings.core.sdk_identity_provider {
        Some(super::identity_provider::Fixture::start(work_root, origin).await?)
    } else {
        None
    };
    let mut sdk_auth = None;
    let mut secrets = BTreeMap::new();
    if let Some(peer) = &identity_peer {
        let source = selected_auth
            .as_ref()
            .ok_or("SDK identity peer requires explicit access bindings")?;
        let text = crate::fencing::private_text(source, 1_048_576)?;
        let mut document: toml::Value =
            toml::from_str(&text).map_err(|_| "Invalid SDK access bindings")?;
        document["providers"] = toml::Value::try_from(json!([peer.configuration(origin)]))
            .map_err(|_| "Cannot encode SDK provider settings")?;
        document
            .as_table_mut()
            .ok_or("Invalid SDK authentication table")?
            .insert(
                "session_ttl_seconds".into(),
                toml::Value::Integer(i64::from(*session_lifetime_seconds)),
            );
        let target = work_root.join("sdk-authentication.toml");
        private(
            &target,
            toml::to_string(&document)
                .map_err(|_| "Cannot encode SDK authentication")?
                .as_bytes(),
        )?;
        sdk_auth = Some(target);
        secrets = peer.secrets.clone();
    }
    let config = AuthConfig::load(
        sdk_auth
            .as_deref()
            .or(selected_auth.as_deref())
            .unwrap_or(&auth_file),
        &secrets,
        true,
    )
    .map_err(|_| "Invalid fixture authentication")?;
    if config.origin != *origin
        || config.project_authorization != settings.core.project_authorization
    {
        return Err("Fixture authentication origin or authorization mismatch".into());
    }
    let registry = ProviderRegistry::connect(config.clone())
        .await
        .map_err(|_| "Controlled identity discovery failed")?;
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|_| "Cannot bind governance HTTP service")?;
    let address = listener
        .local_addr()
        .map_err(|_| "Service address unavailable")?;
    let installation = store
        .installation()
        .await
        .map_err(|_| "Installation unavailable")?
        .ok_or("Installation missing")?;
    let mut state = ServiceState::new(
        installation,
        HttpSettings {
            bind: address,
            active_requests: if settings.core.load_profile { 64 } else { 16 },
            file_streams: 2,
            request_timeout_seconds: 120,
            max_request_bytes: 76 * 1024 * 1024,
        },
    )
    .map_err(|_| "Invalid fixture HTTP settings")?;
    context.attach(&mut state, &settings.core)?;
    if let Some(assessment) = &settings.core.sdk_assessment {
        super::assessment::attach(assessment, base, &context, &mut state).await?;
    }
    ServiceState::attach_assets(
        &mut state,
        AssetBundle::load(ui)?,
        UiBootstrap::new("/api/v1/".into(), "/login/callback".into(), false)?,
    )?;
    let records = Arc::new(
        openmis_server::services::records::RecordServices::new(
            context.native.clone(),
            context.access.clone(),
            context.publication.clone(),
            store.clone(),
            context.read_settings(),
        )
        .map_err(|_| "Invalid native record reader")?,
    );
    let definitions = openmis_server::services::definitions::DefinitionServices::new(
        context.native.clone(),
        context.access.clone(),
        context.publication.clone(),
        store.clone(),
        context.read_settings(),
    )
    .map_err(|_| "Invalid native definition reader")?;
    ServiceState::attach_records(&mut state, records.clone())?;
    ServiceState::attach_definitions(&mut state, definitions)?;
    if let Some(records) = &settings.core.records {
        let services = context.record_services(records, base).await?;
        ServiceState::attach_mutation_queue(&mut state, context.queue.clone())?;
        ServiceState::attach_guided_submissions(
            &mut state,
            services
                .guided_submission_support()
                .ok_or("Guidance enforcement missing")?,
        )?;
    }
    let projection = match &settings.core.files {
        Some(config) => {
            context
                .file_services(&settings.core, config, base, None)
                .await?
                .attach(
                    &context,
                    &settings.core,
                    &mut state,
                    records,
                    *background_projection,
                )
                .await?
        }
        None => None,
    };
    ServiceState::attach_authentication(&mut state, registry, context.access.clone())?;
    if selected_auth.is_some() {
        let services = openmis_server::services::access::AccessServices::new(
            context.native.clone(),
            context.access.clone(),
            context.publication.clone(),
            store.clone(),
            context.read_settings(),
            &config,
        )
        .map_err(|_| "Invalid native access reader")?;
        ServiceState::attach_access(&mut state, services)?;
        if settings.core.records.is_some() {
            ServiceState::attach_access_queue(&mut state, context.queue.clone())?;
        }
    }
    let mut sessions = BTreeMap::new();
    for name in session_users {
        let mut bindings = config
            .bindings
            .iter()
            .filter(|binding| binding.native_user_name == *name);
        let binding = bindings.next().ok_or("Fixture identity binding missing")?;
        if bindings.next().is_some() {
            return Err("Fixture identity binding ambiguous".into());
        }
        let identity = context
            .access
            .by_name(name)
            .await
            .map_err(|_| "Native fixture identity unavailable")?
            .ok_or("Native fixture identity missing")?;
        for mode in ["bearer", "cookie"] {
            let token = random_secret();
            let csrf = random_secret();
            store
                .issue_session(
                    SessionIssue {
                        id: random_secret(),
                        identity_id: identity.identity.id.clone(),
                        provider_id: binding.provider_id.clone(),
                        provider_subject: binding.subject.clone(),
                        mode: mode.into(),
                        token_digest: token_digest(&token),
                        csrf_secret: csrf.clone(),
                        ttl_seconds: *session_lifetime_seconds,
                        identity_expires_at: None,
                    },
                    config.limits,
                )
                .await
                .map_err(|_| "Cannot issue controlled fixture session")?;
            sessions.insert(
                format!("{name}:{mode}"),
                json!({"identity_id":identity.identity.id,"token":token,"csrf":csrf}),
            );
        }
    }
    if let Some(selected) = load_sessions {
        super::load_sessions::issue(
            selected,
            &config,
            &context,
            &store,
            *session_lifetime_seconds,
        )
        .await?;
    }
    let local = socket
        .as_ref()
        .map(tokio::net::UnixListener::bind)
        .transpose()
        .map_err(|_| "Cannot bind private fixture socket")?;
    private(ready_file,&serde_json::to_vec_pretty(&json!({"format":"openmis.governance-service/1","fixture_only":true,"pid":std::process::id(),"endpoint":format!("http://{address}"),"socket":socket,"identity_provider":identity_peer.as_ref().map(|peer|json!({"endpoint":peer.issuer,"socket":peer.socket})),"browser_origin":origin,"sessions":sessions,"deadline_seconds":DEADLINE.as_secs()})).map_err(|_|"Cannot encode private service bindings")?)?;
    let metrics = pool_metrics_file
        .as_ref()
        .map(|path| super::load_metrics::start(path, &context, Some(store.clone())))
        .transpose()?;
    let app = openmis_server::http::app(state);
    let result = match local {
        Some(local) => {
            drop(listener);
            axum::serve(local, app).await
        }
        None => axum::serve(listener, app).await,
    }
    .map_err(|_| "Governance HTTP service stopped unexpectedly".to_owned());
    provider_task.abort();
    if let Some(task) = metrics {
        task.abort();
    }
    if let Some(task) = projection {
        task.abort();
    }
    result
}
