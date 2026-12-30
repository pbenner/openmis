//! HTTP/session/queue/native participant integration in an isolated database copy.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture includes direct-service cases."
)]
mod fixture;
#[path = "model_http/support.rs"]
mod support;
use axum::http::StatusCode;
use fixture::*;
use openmis_server::{
    auth::sessions::random_secret,
    services::model_apply::ModelApplyDispatcher,
    worker::{DispatchOutcome, JobDispatcher},
};
use serde_json::json;
use std::sync::Arc;
use support::{send, setup};
#[tokio::test]
async fn model_http_enforces_strict_approved_sources_and_dispatches_atomic_activation() {
    let f = fixture().await;
    let (http, queue, admin, observer, _provider) = setup(&f).await;
    assert_eq!(
        send(&http, "", "GET", "/api/v1/schema-catalog", None, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, headers, catalog) = send(
        &http,
        &observer,
        "GET",
        "/api/v1/schema-catalog?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert!(headers.contains_key("etag"));
    assert_eq!(catalog["items"][0]["availability"], "available");
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            "/api/v1/schema-catalog?limit=1&limit=2",
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            "/api/v1/models?approved=true",
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let detail_path = format!("/api/v1/schema-catalog/{}", f.baseline.id());
    assert_eq!(
        send(&http, &observer, "GET", &detail_path, None, &[])
            .await
            .0,
        StatusCode::OK
    );
    let request = json!({"source":{"kind":"catalog_release","schema_release_id":f.baseline.id()},"expected_model_revision":f.revision().await});
    let key = random_secret();
    let (status, _, capabilities) =
        send(&http, &admin, "GET", "/api/v1/capabilities", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        capabilities["model_revision"],
        request["expected_model_revision"]
    );
    for operation in [
        "list_schema_catalog",
        "get_schema_release",
        "list_models",
        "get_model",
        "export_model_bundle",
        "preview_model",
        "get_model_preview",
        "apply_model_preview",
        "list_model_applications",
    ] {
        assert!(
            capabilities["operations"]
                .as_array()
                .unwrap()
                .contains(&json!(operation))
        );
    }
    let mut stale = request.clone();
    stale["expected_model_revision"] = json!("native-model:stale");
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/model-previews",
            Some(&stale),
            &[("idempotency-key", &key)]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "POST",
            "/api/v1/model-previews",
            Some(&request),
            &[("idempotency-key", &key)]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    for name in ["bundle", "approved", "review_evidence"] {
        let mut raw = request.clone();
        raw[name] = json!(true);
        assert_eq!(
            send(
                &http,
                &admin,
                "POST",
                "/api/v1/model-previews",
                Some(&raw),
                &[("idempotency-key", &key)]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (status, _, receipt) = send(
        &http,
        &admin,
        "POST",
        "/api/v1/model-previews",
        Some(&request),
        &[("idempotency-key", &key)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    assert_eq!(receipt["state"], "completed");
    let preview = &receipt["result"]["value"];
    let preview_path = format!("/api/v1/model-previews/{}", preview["id"].as_str().unwrap());
    let (status, headers, stored) = send(&http, &admin, "GET", &preview_path, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored, *preview);
    let etag = headers["etag"].to_str().unwrap();
    let payload = json!({"expected_model_revision":preview["current_model_revision"],"bundle_revision":preview["bundle_revision"]});
    let path = format!("{preview_path}/apply");
    let apply_key = random_secret();
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &path,
            Some(&payload),
            &[("idempotency-key", &apply_key), ("if-match", "W/\"weak\"")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &path,
            Some(&payload),
            &[("idempotency-key", &apply_key)]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    let mut raw = payload.clone();
    raw["bundle"] = json!({});
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &path,
            Some(&raw),
            &[("idempotency-key", &apply_key), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, headers, queued) = send(
        &http,
        &admin,
        "POST",
        &path,
        Some(&payload),
        &[("idempotency-key", &apply_key), ("if-match", etag)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    assert_eq!(queued["state"], "queued");
    let location = headers["location"].to_str().unwrap();
    assert_eq!(
        send(&http, &observer, "GET", location, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    let replay = send(
        &http,
        &admin,
        "POST",
        &path,
        Some(&payload),
        &[("idempotency-key", &apply_key), ("if-match", etag)],
    )
    .await;
    assert_eq!(replay.0, StatusCode::ACCEPTED);
    assert_eq!(replay.2["id"], queued["id"]);
    let mut different = payload.clone();
    different["bundle_revision"] = json!("changed");
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &path,
            Some(&different),
            &[("idempotency-key", &apply_key), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let dispatcher = ModelApplyDispatcher::new(f.coordinator(None).await, f.services());
    let owner = queue.new_worker_identity().await.unwrap();
    let claim = Arc::new(
        queue
            .claim(1, &owner, dispatcher.kinds())
            .await
            .unwrap()
            .unwrap(),
    );
    assert!(matches!(
        dispatcher
            .dispatch(queue.clone(), claim.clone())
            .await
            .unwrap(),
        DispatchOutcome::Completed
    ));
    queue.finish(&claim).await.unwrap();
    let (status, _, completed) = send(&http, &admin, "GET", location, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(completed["state"], "completed", "{completed}");
    assert_eq!(completed["result"]["kind"], "model_application");
    let id = completed["result"]["value"]["model_id"].as_str().unwrap();
    for path in [
        "/api/v1/models".into(),
        format!("/api/v1/models/{id}"),
        format!("/api/v1/models/{id}/bundle"),
        format!("/api/v1/model-applications?model_id={id}"),
    ] {
        assert_eq!(
            send(&http, &observer, "GET", &path, None, &[]).await.0,
            StatusCode::OK
        );
    }
    let replay = send(
        &http,
        &admin,
        "POST",
        &path,
        Some(&payload),
        &[("idempotency-key", &apply_key), ("if-match", etag)],
    )
    .await;
    assert_eq!(replay.0, StatusCode::ACCEPTED);
    assert_eq!(replay.2["id"], completed["id"]);
    // Session possession and a historical receipt do not retain administrator
    // authorization after the native grant is revoked in this disposable copy.
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee=(SELECT id FROM persons WHERE user_id='fixture_admin')").execute(&f.native).await.unwrap();
    assert_eq!(
        send(&http, &admin, "GET", location, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &path,
            Some(&payload),
            &[("idempotency-key", &apply_key), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    f.close().await;
}

#[tokio::test]
async fn reviewed_catalog_can_be_inspected_offline_but_cannot_be_activated_without_a_fresh_source_check()
 {
    let f = fixture().await;
    let (http, queue, admin, observer, _provider) = setup(&f).await;
    let proposal = f.approved_proposal().await;
    let selector = json!({"kind":"approved_proposal","proposal_id":proposal.id,"candidate_revision":proposal.candidate.revision});
    let request = json!({"source":selector,"expected_model_revision":f.revision().await});
    let key = random_secret();
    f.source
        .reject_at
        .store(1, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/model-previews",
            Some(&request),
            &[("idempotency-key", &key)]
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    f.source
        .reject_at
        .store(0, std::sync::atomic::Ordering::SeqCst);
    let (status, _, receipt) = send(
        &http,
        &admin,
        "POST",
        "/api/v1/model-previews",
        Some(&request),
        &[("idempotency-key", &key)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    let preview = &receipt["result"]["value"];
    let path = format!(
        "/api/v1/model-previews/{}/apply",
        preview["id"].as_str().unwrap()
    );
    let etag = format!("\"{}\"", preview["revision"].as_str().unwrap());
    let payload = json!({"expected_model_revision":preview["current_model_revision"],"bundle_revision":preview["bundle_revision"]});
    let (status, headers, queued) = send(
        &http,
        &admin,
        "POST",
        &path,
        Some(&payload),
        &[("idempotency-key", &random_secret()), ("if-match", &etag)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    let dispatcher = ModelApplyDispatcher::new(f.coordinator(None).await, f.services());
    let claim = Arc::new(
        queue
            .claim(
                1,
                &queue.new_worker_identity().await.unwrap(),
                dispatcher.kinds(),
            )
            .await
            .unwrap()
            .unwrap(),
    );
    assert!(matches!(
        dispatcher
            .dispatch(queue.clone(), claim.clone())
            .await
            .unwrap(),
        DispatchOutcome::Completed
    ));
    queue.finish(&claim).await.unwrap();
    let (_, _, completed) = send(
        &http,
        &admin,
        "GET",
        headers["location"].to_str().unwrap(),
        None,
        &[],
    )
    .await;
    assert_eq!(completed["state"], "completed", "{completed}");
    f.source
        .reject_at
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let calls = f.source.calls.load(std::sync::atomic::Ordering::SeqCst);
    let (status, _, catalog) =
        send(&http, &observer, "GET", "/api/v1/schema-catalog", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let reviewed = catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["approval_basis"] == "verified_maintainer_review")
        .unwrap();
    assert_eq!(reviewed["proposal_id"], proposal.id);
    assert_eq!(reviewed["availability"], "active");
    let id = reviewed["id"].as_str().unwrap();
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            &format!("/api/v1/schema-catalog/{id}"),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        f.source.calls.load(std::sync::atomic::Ordering::SeqCst),
        calls
    );
    let request = json!({"source":{"kind":"catalog_release","schema_release_id":id},"expected_model_revision":f.revision().await});
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/model-previews",
            Some(&request),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    f.close().await;
}
