//! Actual HTTP routes with controlled issued sessions, a configured provider
//! binding, and the same durable worker/native databases as the adapter tests.
use super::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use openmis_coordination::sessions::SessionIssue;
use openmis_server::{
    auth::{
        sessions::{random_secret, token_digest},
        settings::{AuthConfig, ProviderRegistry},
    },
    config::HttpSettings,
    http::{ServiceState, app},
    services::{
        access::AccessServices,
        access_mutations::{AccessDispatcher, AccessMutationServices},
    },
};
use tower::ServiceExt;

async fn send(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header("authorization", format!("Bearer {token}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let response = app
        .clone()
        .oneshot(
            request
                .body(body.map_or_else(Body::empty, |v| Body::from(v.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1_048_576).await.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    if !status.is_success() {
        dto::Problem::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    }
    (status, headers, value)
}
async fn token(
    h: &support::Harness,
    configuration: &AuthConfig,
    id: &str,
    subject: &str,
) -> String {
    let token = random_secret();
    h.store
        .issue_session(
            SessionIssue {
                id: random_secret(),
                identity_id: id.into(),
                provider_id: "access-http".into(),
                provider_subject: subject.into(),
                mode: "bearer".into(),
                token_digest: token_digest(&token),
                csrf_secret: random_secret(),
                ttl_seconds: 300,
                identity_expires_at: None,
            },
            configuration.limits,
        )
        .await
        .unwrap();
    token
}
async fn mutate(
    harness: (&support::Harness, &AccessDispatcher, &Router),
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
    revision: Option<&str>,
    key: &str,
) -> Value {
    let (h, d, app) = harness;
    let etag = revision.map(|v| format!("\"{v}\""));
    let mut headers = vec![("idempotency-key", key)];
    if let Some(etag) = &etag {
        headers.push(("if-match", etag));
    }
    let (status, _, receipt) = send(app, token, method, path, body.clone(), &headers).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    assert_eq!(receipt["state"], "queued");
    let id = receipt["id"].as_str().unwrap();
    let claim = Arc::new(
        h.queue
            .claim(1, "access-http-test", d.kinds())
            .await
            .unwrap()
            .unwrap(),
    );
    assert_eq!(claim.id(), id);
    assert!(matches!(
        d.dispatch(h.queue.clone(), claim.clone()).await.unwrap(),
        DispatchOutcome::Completed
    ));
    h.queue.finish(&claim).await.unwrap();
    let (status, _, completed) =
        send(app, token, "GET", &format!("/operations/{id}"), None, &[]).await;
    assert_eq!(status, StatusCode::OK, "{completed}");
    assert_eq!(completed["state"], "completed");
    let (status, _, replay) = send(app, token, method, path, body, &headers).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{replay}");
    assert_eq!(replay["id"], id);
    completed["result"]["value"].clone()
}
pub async fn run(
    h: &support::Harness,
    coordinator: Arc<Coordinator>,
    services: NativeServices,
    native: &sqlx::PgPool,
    publication: &Publication,
) {
    let user = format!("access_http_{}", h.key);
    let directory = AccessDirectory::new(native.clone(), true);
    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let root = std::env::temp_dir().join(format!("openmis-access-http-{}", random_secret()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("auth.toml");
    // Issued-session fixture: provider authentication itself is covered by the
    // provider/HTTP-auth suites. No credential handshake is asserted here.
    std::fs::write(
        &path,
        format!(
            r#"origin="https://research.example"
project_authorization=true
project_authorization_users=".*"
[[providers]]
id="access-http"
label="Access HTTP fixture"
kind="ldap"
endpoint="ldap://127.0.0.1:1389"
allow_loopback_plaintext=true
[[bindings]]
provider_id="access-http"
subject="admin"
native_user_name="fixture_admin"
[[bindings]]
provider_id="access-http"
subject="observer"
native_user_name="fixture_observer"
[[bindings]]
provider_id="access-http"
subject="new-person"
native_user_name="{user}"
"#
        ),
    )
    .unwrap();
    let configuration = AuthConfig::load(&path, &BTreeMap::new(), true).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
    let admin_token = token(h, &configuration, &h.actor, "admin").await;
    let observer_token = token(h, &configuration, &observer, "observer").await;
    let dispatcher = AccessDispatcher::new(
        coordinator,
        AccessMutationServices::new(services, &configuration),
    );
    let reads = ReadSettings {
        max_page_size: 200,
        max_scan: 8192,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    };
    let access = AccessServices::new(
        native.clone(),
        directory.clone(),
        publication.clone(),
        h.store.clone(),
        reads,
        &configuration,
    )
    .unwrap();
    let mut state = ServiceState::new(
        h.store.installation().await.unwrap().unwrap(),
        HttpSettings {
            bind: "127.0.0.1:0".parse().unwrap(),
            active_requests: 16,
            file_streams: 4,
            request_timeout_seconds: 10,
            max_request_bytes: 65_536,
        },
    )
    .unwrap();
    ServiceState::attach_control(&mut state, h.store.clone()).unwrap();
    ServiceState::attach_authentication(
        &mut state,
        ProviderRegistry::connect(configuration.clone())
            .await
            .unwrap(),
        directory.clone(),
    )
    .unwrap();
    ServiceState::attach_access(&mut state, access).unwrap();
    ServiceState::attach_access_queue(&mut state, h.queue.clone()).unwrap();
    let app = app(state);
    for path in [
        "/identities?limit=1",
        &format!("/identities/{}", h.actor),
        "/groups?limit=1",
        "/roles?limit=2",
        "/grants?limit=1",
    ] {
        let (status, headers, body) = send(&app, &admin_token, "GET", path, None, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert!(headers.contains_key("etag"));
    }
    assert_eq!(
        send(&app, &observer_token, "GET", "/identities", None, &[])
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send(&app, &observer_token, "GET", "/groups", None, &[])
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let denied_key = random_secret();
    assert_eq!(
        send(
            &app,
            &observer_token,
            "POST",
            "/groups",
            Some(json!({"code":"DENIED_HTTP"})),
            &[("idempotency-key", &denied_key)]
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let person=mutate((h, &dispatcher, &app),&admin_token,"POST","/identities",Some(json!({"user_name":user,"display_name":"HTTP researcher","provider_id":"access-http","provider_subject":"new-person"})),None,&random_secret()).await;
    let id = person["id"].as_str().unwrap();
    let person_path = format!("/identities/{id}");
    let new_token = token(h, &configuration, id, "new-person").await;
    assert_eq!(
        send(&app, &new_token, "GET", "/identities", None, &[])
            .await
            .0,
        StatusCode::FORBIDDEN,
        "Creation grants no permissions"
    );
    assert_eq!(
        send(
            &app,
            &admin_token,
            "PATCH",
            &person_path,
            Some(json!({"display_name":"Edited"})),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    let person = mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "PATCH",
        &person_path,
        Some(json!({"display_name":"Edited 名","email":null})),
        Some(person["revision"].as_str().unwrap()),
        &random_secret(),
    )
    .await;
    let code = format!("ACCESS_HTTP_{}", h.key);
    let group_path = format!("/groups/{code}");
    let memberships_path = format!("{group_path}/memberships");
    let group = mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "POST",
        "/groups",
        Some(json!({"code":code,"description":"created"})),
        None,
        &random_secret(),
    )
    .await;
    let (status, headers, detail) = send(&app, &admin_token, "GET", &group_path, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail, group);
    assert_eq!(
        headers["etag"].to_str().unwrap(),
        format!("\"{}\"", group["revision"].as_str().unwrap())
    );
    let group = mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "PATCH",
        &group_path,
        Some(json!({"description":"updated"})),
        Some(group["revision"].as_str().unwrap()),
        &random_secret(),
    )
    .await;
    assert_eq!(
        send(
            &app,
            &admin_token,
            "PATCH",
            &group_path,
            Some(json!({"description":"stale"})),
            &[
                ("idempotency-key", &random_secret()),
                ("if-match", "\"stale\"")
            ]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    let member = mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "POST",
        &memberships_path,
        Some(json!({"identity_id":id})),
        None,
        &random_secret(),
    )
    .await;
    let (status, _, members) = send(&app, &admin_token, "GET", &memberships_path, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(members["items"], json!([member]));
    let grant=mutate((h, &dispatcher, &app),&admin_token,"POST","/grants",Some(json!({"subject":{"kind":"group","id":code},"role":"OBSERVER","scope":{"kind":"instance"}})),None,&random_secret()).await;
    let (status, _, grants) = send(
        &app,
        &admin_token,
        "GET",
        &format!("/grants?subject_id={code}"),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(grants["items"], json!([grant]));
    assert_eq!(
        send(&app, &new_token, "GET", "/identities", None, &[])
            .await
            .0,
        StatusCode::OK,
        "Existing session sees the new group grant"
    );
    let scoped_admin=mutate((h,&dispatcher,&app),&admin_token,"POST","/grants",Some(json!({"subject":{"kind":"identity","id":observer},"role":"ADMIN","scope":{"kind":"space","entity_id":"OM_FIXTURE"}})),None,&random_secret()).await;
    assert_eq!(
        send(&app, &observer_token, "GET", "/groups", None, &[])
            .await
            .0,
        StatusCode::OK
    );
    let scoped_key = random_secret();
    let scoped_body = json!({"subject":{"kind":"identity","id":id},"role":"USER","scope":{"kind":"space","entity_id":"OM_FIXTURE"}});
    let scoped_grant = mutate(
        (h, &dispatcher, &app),
        &observer_token,
        "POST",
        "/grants",
        Some(scoped_body.clone()),
        None,
        &scoped_key,
    )
    .await;
    mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "DELETE",
        &format!("/grants/{}", scoped_admin["id"].as_str().unwrap()),
        None,
        Some(scoped_admin["revision"].as_str().unwrap()),
        &random_secret(),
    )
    .await;
    assert_eq!(
        send(&app, &observer_token, "GET", "/groups", None, &[])
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (replay_status, _, _) = send(
        &app,
        &observer_token,
        "POST",
        "/grants",
        Some(scoped_body),
        &[("idempotency-key", &scoped_key)],
    )
    .await;
    assert!(
        matches!(replay_status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
        "A revoked session cannot replay a privileged receipt"
    );
    let (_, _, direct) = send(
        &app,
        &admin_token,
        "GET",
        &format!("/grants?subject_id={id}"),
        None,
        &[],
    )
    .await;
    assert_eq!(
        direct["items"],
        json!([scoped_grant]),
        "Rejected replay does not add another native grant"
    );
    mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "DELETE",
        &format!("/grants/{}", scoped_grant["id"].as_str().unwrap()),
        None,
        Some(scoped_grant["revision"].as_str().unwrap()),
        &random_secret(),
    )
    .await;
    let active = mutate(
        (h, &dispatcher, &app),
        &admin_token,
        "PATCH",
        &person_path,
        Some(json!({"active":false})),
        Some(person["revision"].as_str().unwrap()),
        &random_secret(),
    )
    .await;
    assert_eq!(
        send(&app, &new_token, "GET", "/identities", None, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED,
        "Existing session sees identity deactivation"
    );
    for (path, record) in [
        (
            format!("/memberships/{}", member["id"].as_str().unwrap()),
            member,
        ),
        (format!("/grants/{}", grant["id"].as_str().unwrap()), grant),
        (group_path, group),
        (person_path, active),
    ] {
        let result = mutate(
            (h, &dispatcher, &app),
            &admin_token,
            "DELETE",
            &path,
            None,
            Some(record["revision"].as_str().unwrap()),
            &random_secret(),
        )
        .await;
        assert_eq!(result["purged"], true);
    }
}
