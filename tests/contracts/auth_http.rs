//! Actual HTTP routes with native identity lookup and shared PostgreSQL sessions.
#[path = "compatibility_http.rs"]
mod compatibility;
#[path = "dataset_files_http.rs"]
mod dataset_files;
#[path = "definitions_http.rs"]
mod definitions;
#[path = "../../crates/coordination/tests/support/isolated.rs"]
mod isolated;
mod oidc_fixture;
#[path = "operations_http.rs"]
mod operations;
#[path = "records_http.rs"]
mod records;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use openmis_compatibility::openbis_7_0::access::AccessDirectory;
use openmis_contracts::{Wire, dto};
use openmis_coordination::control::{ControlStore, DatabaseConfig, initialize};
use openmis_server::{
    auth::settings::{AuthConfig, ProviderRegistry},
    config::HttpSettings,
    http::{ServiceState, app},
};
use serde_json::{Value, json};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeMap, str::FromStr};
use tower::ServiceExt;

fn control_config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("explicit integration fixture settings")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
async fn pool(prefix: &str) -> sqlx::PgPool {
    let url = std::env::var(format!("OPENMIS_{prefix}_URL")).expect("explicit fixture URL");
    let options = PgConnectOptions::from_str(&url)
        .unwrap()
        .disable_statement_logging();
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap()
}
async fn application(fixture: &oidc_fixture::Fixture, bindings: bool) -> Router {
    app(application_state(fixture, bindings, None).await)
}
async fn application_state(
    fixture: &oidc_fixture::Fixture,
    bindings: bool,
    control: Option<ControlStore>,
) -> std::sync::Arc<ServiceState> {
    application_state_user(fixture, bindings, control, "fixture_observer").await
}
async fn application_state_user(
    fixture: &oidc_fixture::Fixture,
    bindings: bool,
    control: Option<ControlStore>,
    user_name: &str,
) -> std::sync::Arc<ServiceState> {
    let migration = control_config("CONTROL_MIGRATION_TEST");
    let runtime = control_config("CONTROL_RUNTIME_TEST");
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = match control {
        Some(store) => store,
        None => ControlStore::connect(runtime).await.unwrap(),
    };
    let installation = store
        .installation()
        .await
        .unwrap()
        .expect("registered fixture installation");
    let directory = AccessDirectory::new(pool("LEGACY_REJECTION_TEST").await, true);
    let text = format!(
        r#"origin = "https://research.example"
project_authorization = true
project_authorization_users = ".*"
session_ttl_seconds = 300
[[providers]]
id = "http-test"
label = "Fixture identity"
kind = "oidc"
endpoint = "{}"
client_id = "fixture-client"
client_secret_env = "OPENMIS_HTTP_TEST_CLIENT_SECRET"
redirect_uri = "{}"
allow_loopback_plaintext = true
{}"#,
        fixture.issuer,
        oidc_fixture::REDIRECT,
        if bindings {
            "[[bindings]]\nprovider_id = \"http-test\"\nsubject = \"stable-subject\"\nnative_user_name = \"fixture_observer\""
        } else {
            ""
        }
    );
    let text = text.replace("fixture_observer", user_name);
    let root = std::env::temp_dir().join(format!(
        "openmis-auth-http-{}-{}",
        std::process::id(),
        openidconnect::CsrfToken::new_random().secret()
    ));
    std::fs::create_dir(&root).unwrap();
    let file = root.join("providers.toml");
    std::fs::write(&file, text).unwrap();
    if let Ok(endpoint) = std::env::var("OPENMIS_LDAP_TEST_URL") {
        let dn = std::env::var("OPENMIS_LDAP_TEST_DN").unwrap();
        let mut content = std::fs::read_to_string(&file).unwrap();
        content.push_str(&format!("\n[[providers]]\nid=\"ldap-test\"\nlabel=\"LDAP fixture\"\nkind=\"ldap\"\nendpoint={}\nallow_loopback_plaintext=true\n",serde_json::to_string(&endpoint).unwrap()));
        if bindings {
            content.push_str(&format!("[[bindings]]\nprovider_id=\"ldap-test\"\nsubject={}\nnative_user_name=\"fixture_observer\"\n",serde_json::to_string(&dn).unwrap()));
        }
        std::fs::write(&file, content).unwrap();
    }
    let settings = AuthConfig::load(
        &file,
        &BTreeMap::from([(
            "OPENMIS_HTTP_TEST_CLIENT_SECRET".into(),
            oidc_fixture::SECRET.into(),
        )]),
        true,
    )
    .unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(root).unwrap();
    let registry = ProviderRegistry::connect(settings).await.unwrap();
    let mut state = ServiceState::new(
        installation,
        HttpSettings {
            bind: "127.0.0.1:0".parse().unwrap(),
            active_requests: 16,
            file_streams: 4,
            request_timeout_seconds: 10,
            max_request_bytes: 65536,
        },
    )
    .unwrap();
    ServiceState::attach_control(&mut state, store).unwrap();
    ServiceState::attach_authentication(&mut state, registry, directory).unwrap();
    state
}
async fn call(
    app: &Router,
    method: &str,
    path: &str,
    body: Value,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if !body.is_null() {
        request = request.header("content-type", "application/json");
    }
    let response = app
        .clone()
        .oneshot(
            request
                .body(if body.is_null() {
                    Body::empty()
                } else {
                    Body::from(body.to_string())
                })
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 65536)
        .await
        .unwrap()
        .to_vec();
    (status, headers, bytes)
}
fn cookie(headers: &HeaderMap, name: &str) -> String {
    headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with(&format!("{name}=")))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}
async fn begin(app: &Router, fixture: &oidc_fixture::Fixture, mode: &str) -> (Value, HeaderMap) {
    let (status,headers,bytes)=call(app,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":mode,"redirect_uri":oidc_fixture::REDIRECT}),&[("origin","https://research.example")]).await;
    assert_eq!(status, StatusCode::OK);
    dto::SessionInitiation::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let challenge: Value = serde_json::from_slice(&bytes).unwrap();
    let pool = pool("CONTROL_MIGRATION_TEST").await;
    let transient: Value =
        sqlx::query_scalar("SELECT transient FROM openmis_control.login_challenge WHERE id=$1")
            .bind(challenge["challenge_id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    fixture.response(&serde_json::from_value(transient).unwrap(), "valid");
    pool.close().await;
    (challenge, headers)
}
fn completion(challenge: &Value) -> Value {
    let url = url::Url::parse(challenge["authorization_url"].as_str().unwrap()).unwrap();
    let params: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
    json!({"challenge_id":challenge["challenge_id"],"provider_response":{"state":params["state"],"code":"fixture-code"}})
}

#[tokio::test]
async fn shared_sessions_cookie_csrf_rotation_revocation_and_bearer_inspection() {
    let fixture = oidc_fixture::Fixture::start().await;
    let first = application(&fixture, true).await;
    let peer = application(&fixture, true).await;
    let (status, _, bytes) = call(&first, "GET", "/auth/providers", Value::Null, &[]).await;
    assert_eq!(status, StatusCode::OK);
    dto::AuthProviderList::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    for mode in ["cookie", "bearer"] {
        let (challenge, headers) = begin(&first, &fixture, mode).await;
        let binding = if mode == "cookie" {
            cookie(&headers, "__Host-openmis-login")
        } else {
            String::new()
        };
        let completion = completion(&challenge);
        if mode == "cookie" {
            let (status, _, _) = call(
                &peer,
                "POST",
                "/auth/sessions/complete",
                completion.clone(),
                &[("origin", "https://research.example")],
            )
            .await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "challenge needs browser binding"
            );
        }
        let (status, headers, bytes) = call(
            &peer,
            "POST",
            "/auth/sessions/complete",
            completion.clone(),
            &[("origin", "https://research.example"), ("cookie", &binding)],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        dto::Session::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
        let session: Value = serde_json::from_slice(&bytes).unwrap();
        let csrf = headers
            .get("x-csrf-token")
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        let (auth_name, auth_value) = if mode == "cookie" {
            assert!(session.get("access_token").is_none());
            let raw = headers
                .get_all("set-cookie")
                .iter()
                .map(|v| v.to_str().unwrap())
                .find(|v| v.starts_with("__Host-openmis="))
                .unwrap();
            for flag in ["Secure", "HttpOnly", "SameSite=Lax", "Path=/"] {
                assert!(raw.contains(flag));
            }
            ("cookie", cookie(&headers, "__Host-openmis"))
        } else {
            (
                "authorization",
                format!("Bearer {}", session["access_token"].as_str().unwrap()),
            )
        };
        let (status, _, _) = call(
            &peer,
            "POST",
            "/auth/sessions/complete",
            completion,
            &[("origin", "https://research.example"), ("cookie", &binding)],
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "challenge replay rejected"
        );
        let secret = if mode == "cookie" {
            auth_value.split_once('=').unwrap().1
        } else {
            auth_value.split_once(' ').unwrap().1
        };
        let both_cookie = format!("__Host-openmis={secret}");
        let both_bearer = format!("Bearer {secret}");
        assert_eq!(
            call(
                &first,
                "GET",
                "/auth/session",
                Value::Null,
                &[("cookie", &both_cookie), ("authorization", &both_bearer)]
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
        let swapped = if mode == "cookie" {
            ("authorization", both_bearer.as_str())
        } else {
            ("cookie", both_cookie.as_str())
        };
        assert_eq!(
            call(&first, "GET", "/auth/session", Value::Null, &[swapped])
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(
                &first,
                "GET",
                "/auth/session",
                Value::Null,
                &[(auth_name, &auth_value), (auth_name, &auth_value)]
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
        let (status, _, bytes) = call(
            &first,
            "GET",
            "/auth/session",
            Value::Null,
            &[(auth_name, &auth_value)],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        dto::Session::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
        let inspected: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(inspected.get("access_token").is_none());
        assert_eq!(inspected["identity"]["user_name"], "fixture_observer");
        assert_eq!(
            call(
                &first,
                "GET",
                "/capabilities",
                Value::Null,
                &[(auth_name, &auth_value)]
            )
            .await
            .0,
            StatusCode::OK
        );
        if mode == "cookie" {
            assert_eq!(
                call(
                    &peer,
                    "DELETE",
                    "/auth/session",
                    Value::Null,
                    &[(auth_name, &auth_value)]
                )
                .await
                .0,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                call(
                    &peer,
                    "DELETE",
                    "/auth/session",
                    Value::Null,
                    &[
                        (auth_name, &auth_value),
                        ("origin", "https://other.example"),
                        ("x-csrf-token", &csrf)
                    ]
                )
                .await
                .0,
                StatusCode::FORBIDDEN
            );
        }
        let (status, new_headers, new_bytes) = call(
            &peer,
            "POST",
            "/auth/session/refresh",
            Value::Null,
            &[
                (auth_name, &auth_value),
                ("origin", "https://research.example"),
                ("x-csrf-token", &csrf),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let renewed: Value = serde_json::from_slice(&new_bytes).unwrap();
        assert_eq!(renewed["expires_at"], session["expires_at"]);
        assert_eq!(
            call(
                &first,
                "GET",
                "/auth/session",
                Value::Null,
                &[(auth_name, &auth_value)]
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
        let new_auth = if mode == "cookie" {
            cookie(&new_headers, "__Host-openmis")
        } else {
            format!("Bearer {}", renewed["access_token"].as_str().unwrap())
        };
        let new_csrf = new_headers
            .get("x-csrf-token")
            .map(|v| v.to_str().unwrap())
            .unwrap_or("");
        assert_eq!(
            call(
                &first,
                "DELETE",
                "/auth/session",
                Value::Null,
                &[
                    (auth_name, &new_auth),
                    ("origin", "https://research.example"),
                    ("x-csrf-token", new_csrf)
                ]
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            call(
                &peer,
                "GET",
                "/auth/session",
                Value::Null,
                &[(auth_name, &new_auth)]
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn login_rejects_unmapped_subject_unsafe_origin_and_unsupported_modes() {
    let fixture = oidc_fixture::Fixture::start().await;
    let app = application(&fixture, false).await;
    for mode in ["device_code", "credentials"] {
        let (status, _, bytes) = call(
            &app,
            "POST",
            "/auth/sessions",
            json!({"provider_id":"http-test","mode":mode,"session_mode":"bearer"}),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        dto::Problem::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    }
    assert_eq!(call(&app,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":"cookie","redirect_uri":oidc_fixture::REDIRECT}),&[]).await.0,StatusCode::FORBIDDEN);
    let (challenge, _) = begin(&app, &fixture, "bearer").await;
    assert_eq!(
        call(
            &app,
            "POST",
            "/auth/sessions/complete",
            completion(&challenge),
            &[]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "GET",
            "/auth/session",
            Value::Null,
            &[("authorization", "Bearer invalid")]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn ldap_http_credentials_are_mapped_and_never_appear_in_session_inspection() {
    let password = std::env::var("OPENMIS_LDAP_TEST_PASSWORD")
        .expect("Real LDAP fixture required for HTTP credentials flow");
    let fixture = oidc_fixture::Fixture::start().await;
    let app = application(&fixture, true).await;
    let input = |password: &str| json!({"provider_id":"ldap-test","mode":"credentials","session_mode":"bearer","user_name":"fixture_observer","password":password});
    let (status, _, bytes) =
        call(&app, "POST", "/auth/sessions", input("wrong-password"), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!String::from_utf8_lossy(&bytes).contains("wrong-password"));
    let (status, headers, bytes) =
        call(&app, "POST", "/auth/sessions", input(&password), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(&password));
    let auth = format!("Bearer {}", session["access_token"].as_str().unwrap());
    let (status, _, bytes) = call(
        &app,
        "GET",
        "/auth/session",
        Value::Null,
        &[("authorization", &auth)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        serde_json::from_slice::<Value>(&bytes)
            .unwrap()
            .get("access_token")
            .is_none()
    );
    // Removing the binding invalidates an existing persisted session immediately.
    let unmapped = application(&fixture, false).await;
    assert_eq!(
        call(
            &unmapped,
            "GET",
            "/auth/session",
            Value::Null,
            &[("authorization", &auth)]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "DELETE",
            "/auth/session",
            Value::Null,
            &[("authorization", &auth)]
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
}
