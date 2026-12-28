//! Public control operations must authenticate and authorize before exposing state.
use super::*;

#[tokio::test]
async fn management_routes_require_native_instance_administration() {
    let fixture = oidc_fixture::Fixture::start().await;
    let app = application(&fixture, true).await;
    let (challenge, _) = begin(&app, &fixture, "bearer").await;
    let (status, _, bytes) = call(
        &app,
        "POST",
        "/auth/sessions/complete",
        completion(&challenge),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    let bearer = format!("Bearer {}", session["access_token"].as_str().unwrap());
    for (method, path, body) in [
        ("GET", "/compatibility", Value::Null),
        (
            "POST",
            "/compatibility/assessments",
            json!({"profile_id":"untrusted"}),
        ),
        (
            "POST",
            "/handovers",
            json!({"target_family":"openmis","expected_epoch":"0","compatibility_report_id":"unknown"}),
        ),
        ("GET", "/handovers/unknown", Value::Null),
        ("PATCH", "/handovers/unknown", json!({"action":"advance"})),
    ] {
        assert_eq!(
            call(&app, method, path, body.clone(), &[]).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(&app, method, path, body, &[("authorization", &bearer)])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
}

use openmis_compatibility::assessment::{
    InstallationObservation, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use openmis_server::services::compatibility::{
    CompatibilityServices, Error,
    assessment::{AssessmentSource, LocalObservations},
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

// Only the non-SQL fixture observation is stubbed here. Each request recollects
// all three real native catalogs. This test never supplies passing acceptance receipts.
struct FixtureObservation;
impl LocalObservations for FixtureObservation {
    fn collect(
        &self,
        _: bool,
    ) -> Pin<Box<dyn Future<Output = Result<InstallationObservation, Error>> + Send + '_>> {
        Box::pin(async {
            InstallationObservation::from_json(include_bytes!(
                "../../fixtures/openbis-7.0.0/assessment-observation.json"
            ))
            .map_err(|_| Error::Invalid)
        })
    }
}
async fn source() -> AssessmentSource {
    let profile = Profile::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/compatibility-profile.json"
    ))
    .unwrap();
    let observed = InstallationObservation::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/assessment-observation.json"
    ))
    .unwrap();
    let mut databases = BTreeMap::new();
    for (kind, name) in [
        ("main", "openbis_prod"),
        ("messages", "messages_prod"),
        ("pathinfo", "pathinfo_prod"),
    ] {
        let mut endpoint =
            url::Url::parse(&std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap()).unwrap();
        endpoint.set_path(name);
        let options: PgConnectOptions = endpoint.as_str().parse().unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .unwrap();
        databases.insert(
            kind.into(),
            CatalogReader::new(
                pool,
                DatabaseBinding {
                    database: name.into(),
                    system_identifier: observed.databases[kind].configured_cluster.clone(),
                },
                CatalogLimits {
                    max_rows: 100_000,
                    max_bytes: 67_108_864,
                    deadline: Duration::from_secs(8),
                },
            )
            .unwrap(),
        );
    }
    AssessmentSource::new(profile, databases, Arc::new(FixtureObservation)).unwrap()
}
async fn management_app(
    fixture: &oidc_fixture::Fixture,
    db: &isolated::IsolatedStore,
    user: &str,
    collector: bool,
) -> Router {
    let mut state = application_state_user(fixture, true, Some(db.store.clone()), user).await;
    if collector {
        let service = CompatibilityServices::new(
            db.store.clone(),
            AccessDirectory::new(pool("LEGACY_REJECTION_TEST").await, true),
            vec![source().await],
            Duration::from_secs(9),
            65536,
        )
        .unwrap();
        ServiceState::attach_compatibility(&mut state, service).unwrap();
    }
    app(state)
}
pub(super) async fn login(
    app: &Router,
    fixture: &oidc_fixture::Fixture,
    db: &isolated::IsolatedStore,
) -> String {
    let (status,_,bytes)=call(app,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":"bearer","redirect_uri":oidc_fixture::REDIRECT}),&[("origin","https://research.example")]).await;
    assert_eq!(status, StatusCode::OK);
    let challenge: Value = serde_json::from_slice(&bytes).unwrap();
    let transient: Value =
        sqlx::query_scalar("SELECT transient FROM openmis_control.login_challenge WHERE id=$1")
            .bind(challenge["challenge_id"].as_str().unwrap())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    fixture.response(&serde_json::from_value(transient).unwrap(), "valid");
    let (status, _, bytes) = call(
        app,
        "POST",
        "/auth/sessions/complete",
        completion(&challenge),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    format!("Bearer {}", session["access_token"].as_str().unwrap())
}
fn operation(status: StatusCode, bytes: &[u8]) -> Value {
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(bytes)
    );
    dto::Operation::from_json(std::str::from_utf8(bytes).unwrap()).unwrap();
    let value: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(value["state"], "completed");
    value
}
#[tokio::test]
async fn assessments_and_handover_actions_are_atomic_replayable_and_never_grant_host_authority() {
    let fixture = oidc_fixture::Fixture::start().await;
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    sqlx::query("UPDATE openmis_control.installation SET active_family='openbis',mode='read_only',epoch=0,admission_open=false WHERE singleton").execute(&db.admin).await.unwrap();
    let first = management_app(&fixture, &db, "fixture_admin", true).await;
    let peer = management_app(&fixture, &db, "fixture_admin", false).await;
    let bearer = login(&first, &fixture, &db).await;
    let auth = [("authorization", bearer.as_str())];
    assert_eq!(
        call(&first, "GET", "/compatibility", Value::Null, &auth)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let input = json!({"profile_id":"openbis-7.0.0-pg18.7-candidate","include_storage":false});
    let headers = [auth[0], ("idempotency-key", "management-assess-0001")];
    let (status, response, bytes) = call(
        &first,
        "POST",
        "/compatibility/assessments",
        input.clone(),
        &headers,
    )
    .await;
    let assessed = operation(status, &bytes);
    assert_eq!(response["cache-control"], "no-store");
    let report = &assessed["result"]["value"];
    dto::CompatibilityReport::from_json(&report.to_string()).unwrap();
    assert_ne!(report["state"], "compatible");
    assert_eq!(report["certified_capabilities"], json!([]));
    assert_eq!(report["source_commit"], Value::Null);
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "acceptance-evidence")
    );
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "missing-evidence" && i["resource"] == "storage")
    );
    assert!(
        report["database_revision"]
            .as_str()
            .unwrap()
            .contains("main:213")
    );
    let (status, _, bytes) = call(
        &peer,
        "POST",
        "/compatibility/assessments",
        input.clone(),
        &headers,
    )
    .await;
    assert_eq!(
        operation(status, &bytes)["id"],
        assessed["id"],
        "Replay works without a collector or write ownership"
    );
    let (status, h, body) = call(&peer, "GET", "/compatibility", Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        h["etag"],
        format!("\"{}\"", report["revision"].as_str().unwrap())
    );
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), *report);
    assert_eq!(
        call(
            &first,
            "POST",
            "/compatibility/assessments",
            json!({"profile_id":"other"}),
            &headers
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &first,
            "GET",
            response["location"]
                .to_str()
                .unwrap()
                .strip_prefix("/api/v1")
                .unwrap(),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::OK
    );
    let create = json!({"target_family":"openmis","expected_epoch":"0","compatibility_report_id":report["id"]});
    let headers = [auth[0], ("idempotency-key", "management-handover-0001")];
    assert_eq!(
        call(&first, "POST", "/handovers", create.clone(), &headers)
            .await
            .0,
        StatusCode::CONFLICT,
        "An unenrolled epoch must not create a transfer that blocks initial local enrollment"
    );
    // Control-plane fixture only: emulate the already-tested local enrollment result.
    sqlx::query("UPDATE openmis_control.installation SET epoch=1 WHERE singleton")
        .execute(&db.admin)
        .await
        .unwrap();
    let mut create = create;
    create["expected_epoch"] = json!("1");
    let (status, _, bytes) = call(&first, "POST", "/handovers", create.clone(), &headers).await;
    let created = operation(status, &bytes);
    let handover = &created["result"]["value"];
    assert_eq!(handover["state"], "draining_legacy");
    assert!(handover["completed_checks"].as_array().unwrap().is_empty());
    let path = format!("/handovers/{}", handover["id"].as_str().unwrap());
    let (status, _, bytes) = call(&peer, "POST", "/handovers", create, &headers).await;
    assert_eq!(operation(status, &bytes)["id"], created["id"]);
    let (status, h, _) = call(&peer, "GET", &path, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    let etag = h["etag"].to_str().unwrap();
    let notes = json!({"action":"record_evidence","evidence":[{"check":"database_fencing","observed_value":"client claims success","evidence_ref":"https://operator.invalid/evidence","observed_at":"2026-12-28T00:00:00Z"}]});
    let note_headers = [
        auth[0],
        ("idempotency-key", "management-evidence-0001"),
        ("if-match", etag),
    ];
    let (status, _, bytes) = call(&first, "PATCH", &path, notes.clone(), &note_headers).await;
    let noted = operation(status, &bytes);
    assert_eq!(noted["result"]["value"]["completed_checks"], json!([]));
    let (status, _, bytes) = call(&peer, "PATCH", &path, notes, &note_headers).await;
    assert_eq!(operation(status, &bytes)["id"], noted["id"]);
    let stale = [
        auth[0],
        ("idempotency-key", "management-advance-stale"),
        ("if-match", etag),
    ];
    assert_eq!(
        call(&first, "PATCH", &path, json!({"action":"advance"}), &stale)
            .await
            .0,
        StatusCode::PRECONDITION_FAILED
    );
    let etag = format!(
        "\"{}\"",
        noted["result"]["value"]["revision"].as_str().unwrap()
    );
    let headers = [
        auth[0],
        ("idempotency-key", "management-advance-0001"),
        ("if-match", &etag),
    ];
    assert_eq!(
        call(
            &first,
            "PATCH",
            &path,
            json!({"action":"advance","command":"touch /must-never-execute"}),
            &headers
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, _, bytes) = call(
        &first,
        "PATCH",
        &path,
        json!({"action":"advance"}),
        &headers,
    )
    .await;
    let advanced = operation(status, &bytes);
    assert_eq!(advanced["result"]["value"]["state"], "draining_legacy");
    assert_eq!(advanced["result"]["value"]["completed_checks"], json!([]));
    assert!(
        advanced["result"]["value"]["blocking_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap().contains("local operator"))
    );
    let installation = db.store.installation().await.unwrap().unwrap();
    assert_eq!(installation.epoch, 1);
    assert!(!installation.admission_open);
    assert_eq!(
        installation.active_family,
        openmis_coordination::installation::ActiveFamily::Openbis
    );
    let etag = format!(
        "\"{}\"",
        advanced["result"]["value"]["revision"].as_str().unwrap()
    );
    let headers = [
        auth[0],
        ("idempotency-key", "management-abort-0001"),
        ("if-match", &etag),
    ];
    let (status,_,bytes)=call(&peer,"PATCH",&path,json!({"action":"abort_before_activation","reason":"Operator stopped before physical retirement"}),&headers).await;
    assert_eq!(
        operation(status, &bytes)["result"]["value"]["state"],
        "blocked"
    );
    assert!(
        db.store
            .handover_blockers(handover["id"].as_str().unwrap())
            .await
            .unwrap()
            .is_empty(),
        "Completed management receipts cannot block their own drain"
    );
    verify_rollback_and_epoch_boundary(&db, &created, &assessed).await;
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('native:access',1)").execute(&db.admin).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES('native:access',$1)").bind(assessed["id"].as_str().unwrap()).execute(&db.admin).await.unwrap();
    assert_eq!(
        call(&peer, "GET", "/compatibility", Value::Null, &auth)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("/operations/{}", created["id"].as_str().unwrap()),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    sqlx::query("DELETE FROM openmis_control.publication_barrier WHERE resource='native:access'")
        .execute(&db.admin)
        .await
        .unwrap();
    let observer = management_app(&fixture, &db, "fixture_observer", false).await;
    // Same persisted session with a changed native binding is invalidated.
    assert_eq!(
        call(
            &observer,
            "GET",
            &format!("/operations/{}", created["id"].as_str().unwrap()),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let observer_token = login(&observer, &fixture, &db).await;
    assert_eq!(
        call(
            &observer,
            "GET",
            &format!("/operations/{}", created["id"].as_str().unwrap()),
            Value::Null,
            &[("authorization", &observer_token)]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    db.admin.close().await;
    db.store.close().await;
}

async fn verify_rollback_and_epoch_boundary(
    db: &isolated::IsolatedStore,
    created: &Value,
    assessed: &Value,
) {
    use openmis_coordination::{
        management::{ManagementAction, ManagementError},
        operation::{OperationRequest, RequestIdentity},
    };
    let id = created["result"]["value"]["id"].as_str().unwrap();
    let before = db.store.handover(id).await.unwrap().unwrap();
    let request = OperationRequest {
        principal: "atomic-management-fixture".into(),
        idempotency_key: "management-rollback-0001".into(),
        identity: RequestIdentity {
            operation_id: "update_handover".into(),
            target: format!("handover:{id}"),
            payload: json!({"action":"abort_before_activation","reason":"Must roll back"}),
            preconditions: BTreeMap::new(),
        },
    };
    let failed = db
        .store
        .execute_management(
            request.clone(),
            ManagementAction::Abort {
                id: id.into(),
                revision: before.revision,
                reason: "Must roll back".into(),
            },
            4096,
            |_| Err(ManagementError::Invalid),
        )
        .await;
    assert!(matches!(failed, Err(ManagementError::Invalid)));
    assert_eq!(
        db.store.handover(id).await.unwrap().unwrap(),
        before,
        "Handover effect rolls back when receipt representation fails"
    );
    assert!(
        db.store
            .management_replay(&request)
            .await
            .unwrap()
            .is_none()
    );
    let assessment_id = assessed["id"].as_str().unwrap();
    let epoch: i64 = sqlx::query_scalar(
        "SELECT owner_epoch FROM openmis_control.operation WHERE id=$1 AND control_only",
    )
    .bind(assessment_id)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(epoch, 0);
    let result = sqlx::query("UPDATE openmis_control.operation SET control_only=false WHERE id=$1")
        .bind(assessment_id)
        .execute(&db.admin)
        .await;
    assert!(result.is_err(), "The control-only identity is immutable");
    let result=sqlx::query("INSERT INTO openmis_control.participant(operation_id,resource,kind,transaction_id,generation_epoch,state) VALUES($1,'forbidden-native','storage','forbidden-native-transaction',1,'declared')").bind(assessment_id).execute(&db.admin).await;
    assert!(
        result.is_err(),
        "Control-only requests cannot gain native participants"
    );
    let result = sqlx::query(
        "UPDATE openmis_control.compatibility_report SET document=document WHERE id=$1",
    )
    .bind(assessed["result"]["value"]["id"].as_str().unwrap())
    .execute(&db.admin)
    .await;
    assert!(result.is_err(), "Assessment observations are immutable");
}
