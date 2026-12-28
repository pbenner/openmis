use super::*;
use openmis_compatibility::openbis_7_0::records::ReadSettings;
use openmis_coordination::publication::{Publication, ReadLimits};
use openmis_server::services::records::RecordServices;
use std::time::Duration;

pub(super) async fn reader_app(
    fixture: &oidc_fixture::Fixture,
    store: &ControlStore,
    writes: bool,
) -> Router {
    let mut state = application_state(fixture, true, Some(store.clone())).await;
    let native = pool("LEGACY_REJECTION_TEST").await;
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 16384,
            max_response_bytes: 8_388_608,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let reads = ReadSettings {
        max_page_size: 200,
        max_scan: 8192,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    };
    let services = RecordServices::new(
        native.clone(),
        AccessDirectory::new(native.clone(), true),
        publication.clone(),
        store.clone(),
        reads,
    )
    .unwrap();
    let definitions = openmis_server::services::definitions::DefinitionServices::new(
        native.clone(),
        AccessDirectory::new(native, true),
        publication,
        store.clone(),
        reads,
    )
    .unwrap();
    ServiceState::attach_records(&mut state, services).unwrap();
    ServiceState::attach_definitions(&mut state, definitions).unwrap();
    if writes {
        let queue = openmis_coordination::jobs::JobQueue::new(
            store.clone(),
            openmis_coordination::jobs::JobLimits {
                max_pending: 4,
                max_running: 2,
                max_request_bytes: 65536,
                lease_seconds: 30,
            },
        )
        .unwrap();
        ServiceState::attach_mutation_queue(&mut state, queue).unwrap();
    }
    app(state)
}
#[tokio::test]
async fn canonical_http_reads_use_shared_cursors_etags_visibility_and_exact_native_values() {
    let fixture = oidc_fixture::Fixture::start().await;
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let first = reader_app(&fixture, &db.store, false).await;
    let second = reader_app(&fixture, &db.store, false).await;
    assert_eq!(
        call(&first, "GET", "/entities/objects", Value::Null, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (status,_,bytes)=call(&first,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":"bearer","redirect_uri":oidc_fixture::REDIRECT}),&[("origin","https://research.example")]).await;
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
        &first,
        "POST",
        "/auth/sessions/complete",
        completion(&challenge),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    let bearer = format!("Bearer {}", session["access_token"].as_str().unwrap());
    let auth = [("authorization", bearer.as_str())];
    let native = pool("LEGACY_REJECTION_TEST").await;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&native)
        .await
        .unwrap();
    for kind in ["spaces", "projects", "collections", "objects", "datasets"] {
        let (status, headers, bytes) = call(
            &first,
            "GET",
            &format!("/entities/{kind}"),
            Value::Null,
            &auth,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{kind}: {}",
            String::from_utf8_lossy(&bytes)
        );
        assert_eq!(headers["cache-control"], "no-store");
        let page = dto::EntityPage::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert!(!page.items.is_empty(), "{kind}");
    }
    let (status, headers, bytes) = call(
        &first,
        "GET",
        &format!("/entities/objects/{id}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail = dto::Entity::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(headers["etag"], format!("\"{}\"", detail.revision.0));
    let detail: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        detail["properties"]["OM_FIXTURE_INTEGER"]["value"],
        "9007199254740993"
    );
    assert!(
        detail["properties"]["OM_FIXTURE_JSON"]["value"]
            .as_str()
            .unwrap()
            .contains("9007199254740993")
    );
    for (suffix, schema) in [("relations", "RelationPage"), ("history", "HistoryPage")] {
        let (status, _, bytes) = call(
            &first,
            "GET",
            &format!("/entities/objects/{id}/{suffix}?limit=2"),
            Value::Null,
            &auth,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{suffix}: {}",
            String::from_utf8_lossy(&bytes)
        );
        openmis_contracts::decode(
            &format!("openapi.json#/components/schemas/{schema}"),
            std::str::from_utf8(&bytes).unwrap(),
        )
        .unwrap();
    }
    let (_, _, bytes) = call(
        &first,
        "GET",
        "/entities/objects?limit=1",
        Value::Null,
        &auth,
    )
    .await;
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    let cursor = page["page"]["next_cursor"]
        .as_str()
        .expect("fixture has several objects");
    let (status, _, bytes) = call(
        &second,
        "GET",
        &format!("/entities/objects?limit=1&cursor={cursor}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let next: Value = serde_json::from_slice(&bytes).unwrap();
    assert_ne!(page["items"][0]["id"], next["items"][0]["id"]);
    for path in [
        format!("/entities/objects?limit=2&cursor={cursor}"),
        format!("/entities/datasets?limit=1&cursor={cursor}"),
        "/entities/objects?limit=1&limit=2".into(),
        "/entities/objects?limit=201".into(),
    ] {
        assert_eq!(
            call(&second, "GET", &path, Value::Null, &auth).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        call(
            &first,
            "GET",
            "/entities/objects?sort=code",
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, _, bytes) = call(&first, "GET", "/entities/spaces", Value::Null, &auth).await;
    let visible: Value = serde_json::from_slice(&bytes).unwrap();
    let all: Vec<String> = sqlx::query_scalar("SELECT code FROM spaces ORDER BY id")
        .fetch_all(&native)
        .await
        .unwrap();
    let hidden = all
        .iter()
        .find(|code| {
            !visible["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == **code)
        })
        .unwrap();
    for space in [hidden.as_str(), "missing-space"] {
        let (status, _, bytes) = call(
            &first,
            "GET",
            &format!("/entities/spaces/{space}"),
            Value::Null,
            &auth,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["code"], "not_found");
    }
    // A real publication version change invalidates a persisted cross-replica
    // cursor; it must not silently skip or duplicate records in a different view.
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('records:objects',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1").execute(&db.admin).await.unwrap();
    let (status, _, bytes) = call(
        &second,
        "GET",
        &format!("/entities/objects?limit=1&cursor={cursor}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["code"],
        "stale_cursor"
    );
    let writer = reader_app(&fixture, &db.store, true).await;
    let update =
        json!({"properties":{"OM_FIXTURE_VARCHAR":{"kind":"text","value":"queued value"}}});
    let etag = format!("\"{}\"", detail["revision"].as_str().unwrap());
    let headers = [
        ("authorization", bearer.as_str()),
        ("idempotency-key", "http-native-queued-update"),
        ("if-match", etag.as_str()),
    ];
    let path = format!("/entities/objects/{id}");
    assert_eq!(
        call(&writer, "PATCH", &path, update.clone(), &auth).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&writer, "PATCH", &path, update.clone(), &headers[..2])
            .await
            .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        call(&first, "PATCH", &path, update.clone(), &headers)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (status, response_headers, bytes) =
        call(&writer, "PATCH", &path, update.clone(), &headers).await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let pending = dto::Operation::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(pending.state, dto::OperationState::Queued);
    let location = response_headers["location"]
        .to_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap();
    let revision = response_headers["etag"].to_str().unwrap();
    let (status, _, bytes) = call(&second, "GET", location, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["id"],
        pending.id.0
    );
    let (status, _, bytes) = call(&writer, "PATCH", &path, update.clone(), &headers).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["id"],
        pending.id.0
    );
    assert_eq!(
        call(&writer, "PATCH", &path, json!({"properties":{}}), &headers)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (status, _, bytes) = call(
        &second,
        "GET",
        "/operations?state=queued",
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["items"][0]["id"],
        pending.id.0
    );
    let cancellation_headers = [
        ("authorization", bearer.as_str()),
        ("idempotency-key", "http-native-cancel-queued"),
        ("if-match", revision),
    ];
    assert_eq!(
        call(
            &writer,
            "POST",
            &format!("{location}/cancel"),
            json!({"reason":"Stop before native validation"}),
            &cancellation_headers
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let (status, _, bytes) = call(&second, "GET", location, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["state"],
        "cancelled"
    );
    let (status, _, bytes) = call(&writer, "PATCH", &path, update, &headers).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["state"],
        "cancelled"
    );
    // Transport replay must use durable receipt identity before rereading a
    // target that can now be missing. Native scope retention is exercised by
    // the separate real worker integration; this is a rejected dispatch receipt.
    let queue = openmis_coordination::jobs::JobQueue::new(
        db.store.clone(),
        openmis_coordination::jobs::JobLimits {
            max_pending: 4,
            max_running: 2,
            max_request_bytes: 65536,
            lease_seconds: 30,
        },
    )
    .unwrap();
    let missing_target = openmis_compatibility::openbis_7_0::records::record_resource(
        openmis_compatibility::openbis_7_0::records::RecordKind::Spaces,
        "MISSING_RETRY_TARGET",
    );
    let retry_request = openmis_coordination::operation::OperationRequest {
        principal: session["identity"]["id"].as_str().unwrap().into(),
        idempotency_key: "http-missing-target-retry".into(),
        identity: openmis_coordination::operation::RequestIdentity {
            operation_id: "delete_entity".into(),
            target: missing_target,
            payload: json!({}),
            preconditions: std::collections::BTreeMap::from([(
                "if-match".into(),
                "\"original-revision\"".into(),
            )]),
        },
    };
    queue
        .submit_visible(retry_request, vec!["native:definitions".into()])
        .await
        .unwrap();
    let claim = queue
        .claim(1, "http-rejected-dispatch", &["delete_entity".into()])
        .await
        .unwrap()
        .unwrap();
    queue.reject(&claim, "not_found").await.unwrap();
    let (status, _, bytes) = call(
        &writer,
        "DELETE",
        "/entities/spaces/MISSING_RETRY_TARGET",
        Value::Null,
        &[
            ("authorization", bearer.as_str()),
            ("idempotency-key", "http-missing-target-retry"),
            ("if-match", "\"original-revision\""),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let retried: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(retried["id"], claim.id());
    assert_eq!(retried["state"], "failed");
    assert_eq!(retried["error"]["status"], 404);
    let barrier = super::operations::seed(
        &db.store,
        session["identity"]["id"].as_str().unwrap(),
        "public-http-read-barrier",
    )
    .await;
    let record_resource = openmis_compatibility::openbis_7_0::records::record_resource(
        openmis_compatibility::openbis_7_0::records::RecordKind::Objects,
        &id,
    );
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT(resource) DO NOTHING").bind(&record_resource).execute(&db.admin).await.unwrap();
    sqlx::query(
        "INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES($1,$2)",
    )
    .bind(
        openmis_compatibility::openbis_7_0::records::record_resource(
            openmis_compatibility::openbis_7_0::records::RecordKind::Objects,
            &id,
        ),
    )
    .bind(barrier)
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        call(
            &first,
            "GET",
            &format!("/entities/objects/{id}"),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    native.close().await;
}
