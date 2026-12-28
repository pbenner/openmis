//! Same-key replay and current HTTP receipt visibility after actual native completion.
use super::{Config, connect, evidence::Evidence, limits};
use openmis_coordination::{
    control::ControlStore,
    operation::{AdmissionEvidence, OperationError},
};
use serde_json::json;
use std::{
    error::Error,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub async fn run(
    config: &Config,
    store: ControlStore,
    evidence: &Evidence,
    action: &str,
) -> Result<(), Box<dyn Error>> {
    if action == "access-audit" {
        return http(config, store, evidence).await;
    }
    let calls = AtomicUsize::new(0);
    let validate = || async {
        calls.fetch_add(1, Ordering::SeqCst);
        let mut connection = connect(&config.databases[0].connection.url)
            .await
            .map_err(|_| OperationError::Unavailable)?;
        let amount: i64 =
            sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                .bind(&config.record_id)
                .fetch_one(&mut connection)
                .await
                .map_err(|_| OperationError::Unavailable)?;
        if amount != 0 {
            Err(OperationError::PreconditionFailed)
        } else {
            Err(OperationError::Invalid)
        }
    };
    let replay = store
        .admit_operation(config.request(), config.epoch, limits(), validate)
        .await?;
    if !replay.replayed || calls.load(Ordering::SeqCst) != 0 {
        return Err("Replay reexecuted fresh preconditions".into());
    }
    let mut different = config.request();
    different.identity.payload = json!({"value":2});
    let different = store
        .admit_operation(different, config.epoch, limits(), validate)
        .await;
    if !matches!(different, Err(OperationError::Conflict)) || calls.load(Ordering::SeqCst) != 0 {
        return Err("Changed intent did not conflict before validation".into());
    }
    let mut fresh = config.request();
    fresh.idempotency_key.push_str("-fresh");
    let fresh = store
        .admit_operation(fresh, config.epoch, limits(), validate)
        .await;
    if !matches!(fresh, Err(OperationError::PreconditionFailed))
        || calls.load(Ordering::SeqCst) != 1
    {
        return Err("Fresh request did not reject the measured native precondition".into());
    }
    let mut other = config.request();
    other.principal = "another-fixture-principal".into();
    let other = store
        .admit_operation(other, config.epoch, limits(), || async {
            Ok(AdmissionEvidence {
                participants: vec![],
                allocated_ids: vec![],
                targets: vec![config.record_id.clone()],
            })
        })
        .await?;
    evidence.report("replay-audit.json",&json!({"same_intent_stale_precondition":{"outcome":"replayed","validation_calls":0},"different_intent_same_key":{"status":409,"error":"conflict","boundary":"operation-admission"},"new_key_stale_precondition":{"status":409,"error":"precondition_failed","native_amount":1,"boundary":"operation-admission"},"other_operation_id":other.operation.id}))?;
    Ok(())
}

struct Visibility {
    allowed: AtomicBool,
    target: String,
}
impl openmis_server::http::operations::OperationVisibility for Visibility {
    fn visible<'a>(
        &'a self,
        context: &'a openmis_domain::authorization::AccessContext,
        operation: &'a openmis_coordination::operation::OperationRecord,
        now: i64,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<bool, openmis_server::http::operations::VisibilityError>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            Ok(self.allowed.load(Ordering::SeqCst)
                && context.identity.valid_at(now)
                && operation
                    .targets
                    .iter()
                    .all(|target| target == &self.target))
        })
    }
}
async fn http(
    config: &Config,
    store: ControlStore,
    evidence: &Evidence,
) -> Result<(), Box<dyn Error>> {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use openmis_compatibility::openbis_7_0::access::AccessDirectory;
    use openmis_coordination::sessions::{AuthLimits, SessionIssue};
    use openmis_server::{
        auth::{
            sessions::{random_secret, token_digest},
            settings::{AuthConfig, ProviderRegistry},
        },
        config::HttpSettings,
        http::{ServiceState, app},
    };
    use sqlx::{
        ConnectOptions,
        postgres::{PgConnectOptions, PgPoolOptions},
    };
    use tower::ServiceExt;
    let options: PgConnectOptions = config
        .native_access_url
        .as_deref()
        .ok_or("Read-only native access endpoint required")?
        .parse()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only=on")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options.disable_statement_logging())
        .await?;
    let directory = AccessDirectory::new(pool.clone(), true);
    let identity = directory
        .by_name("fixture_observer")
        .await?
        .ok_or("Native observer fixture missing")?;
    if identity.identity.id != config.principal {
        return Err("Receipt initiator does not match the native fixture identity".into());
    }
    let auth_file = config.root.join("evidence/receipt-auth.toml");
    fs::write(
        &auth_file,
        r#"origin="https://receipt-fixture.invalid"
project_authorization=true
project_authorization_users=".*"
[[providers]]
id="receipt-fixture"
label="Seeded fixture session"
kind="ldap"
endpoint="ldaps://directory.invalid"
[[bindings]]
provider_id="receipt-fixture"
subject="receipt-fixture-subject"
native_user_name="fixture_observer"
"#,
    )?;
    // Session issuance is fixture setup. Provider protocol verification has its
    // separate real LDAP/OIDC suite; each HTTP request still checks native access.
    let registry = ProviderRegistry::connect(
        AuthConfig::load(&auth_file, &Default::default(), true)
            .map_err(|_| "Fixture authentication config failed")?,
    )
    .await
    .map_err(|_| "Fixture provider registry failed")?;
    let token = random_secret();
    store
        .issue_session(
            SessionIssue {
                id: random_secret(),
                identity_id: config.principal.clone(),
                provider_id: "receipt-fixture".into(),
                provider_subject: "receipt-fixture-subject".into(),
                mode: "bearer".into(),
                token_digest: token_digest(&token),
                csrf_secret: random_secret(),
                ttl_seconds: 300,
                identity_expires_at: None,
            },
            AuthLimits {
                max_sessions: 16,
                max_sessions_per_identity: 4,
                max_challenges: 8,
            },
        )
        .await?;
    let installation = store.installation().await?.ok_or("Installation missing")?;
    let mut state = ServiceState::new(
        installation,
        HttpSettings {
            bind: "127.0.0.1:0".parse()?,
            active_requests: 4,
            file_streams: 2,
            request_timeout_seconds: 10,
            max_request_bytes: 65536,
        },
    )
    .map_err(|_| "HTTP state unavailable")?;
    ServiceState::attach_control(&mut state, store).map_err(|_| "Cannot attach control")?;
    ServiceState::attach_authentication(&mut state, registry, directory)
        .map_err(|_| "Cannot attach identity")?;
    let visibility = Arc::new(Visibility {
        allowed: AtomicBool::new(true),
        target: config.record_id.clone(),
    });
    ServiceState::attach_operation_visibility(&mut state, visibility.clone())
        .map_err(|_| "Cannot attach fixture visibility")?;
    let application = app(state);
    let call = |id: String| {
        let application = application.clone();
        let token = token.clone();
        async move {
            let response = application
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/v1/operations/{id}"))
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())?,
                )
                .await?;
            let status = response.status().as_u16();
            let body = to_bytes(response.into_body(), 8192).await?;
            Ok::<_, Box<dyn Error>>((status, serde_json::from_slice::<serde_json::Value>(&body)?))
        }
    };
    let id = config
        .operation_id
        .as_deref()
        .ok_or("Receipt ID required")?;
    let (own, body) = call(id.into()).await?;
    if own != 200 || body["result_pruned"] != true {
        return Err("Authenticated HTTP receipt did not expose the pruned outcome".into());
    }
    let audit: serde_json::Value =
        serde_json::from_slice(&fs::read(config.root.join("evidence/replay-audit.json"))?)?;
    let (other, _) = call(
        audit["other_operation_id"]
            .as_str()
            .ok_or("Other receipt ID missing")?
            .into(),
    )
    .await?;
    visibility.allowed.store(false, Ordering::SeqCst);
    let (revoked, _) = call(id.into()).await?;
    if other != 404 || revoked != 404 {
        return Err("HTTP receipt leaked after principal or target denial".into());
    }
    evidence.report("access-audit.json",&json!({"other_principal_read":{"status":other},"revoked_access_replay":{"status":revoked},"authorized_pruned_receipt":{"status":own},"target_policy":"controlled fixture adapter; current native identity/grants checked per request"}))?;
    pool.close().await;
    Ok(())
}
