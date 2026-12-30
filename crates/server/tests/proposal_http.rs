//! Authenticated proposal routes against isolated native/control databases.
#[path = "model_activation/fixture.rs"]
#[allow(dead_code, reason = "Shared fixture includes direct activation tests.")]
mod fixture;
#[path = "model_http/support.rs"]
#[allow(
    dead_code,
    reason = "Shared HTTP setup also supports model/process routes."
)]
mod support;
use axum::{Router, http::StatusCode};
use fixture::*;
#[path = "proposal_http/access_race.rs"]
mod access_race;
use openmis_server::{
    auth::sessions::random_secret,
    http::{ServiceState, app},
    services::proposals::ProposalHttpServices,
};
use serde_json::{Value, json};
use std::sync::{Arc, atomic::Ordering};
use support::send;
async fn http(f: &Fixture) -> (Router, String, String, support::oidc_fixture::Fixture) {
    let (mut state, _queue, admin, observer, provider) =
        support::state_with_limits(f, 72 * 1024 * 1024, 60).await;
    ServiceState::attach_proposals(
        &mut state,
        Arc::new(ProposalHttpServices::new(Arc::new(f.proposals()), f.verifier(), 2).unwrap()),
    )
    .unwrap();
    (app(state), admin, observer, provider)
}
fn draft(f: &Fixture) -> Value {
    let mut bundle = f.bundle.clone();
    bundle.definitions.property_definitions[0].label.default = "Proposed score label".into();
    json!({"title":"Proposed quality label","rationale":"Steward feedback","base_schema_release_ids":[f.baseline.id()],"candidate_bundle":bundle})
}
async fn create(http: &Router, token: &str, draft: &Value) -> Value {
    let (status, _, receipt) = send(
        http,
        token,
        "POST",
        "/api/v1/schema-proposals",
        Some(draft),
        &[("idempotency-key", &random_secret())],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    receipt
}
#[tokio::test]
async fn proposal_routes_preserve_exact_candidates_audit_and_offline_review_packages() {
    let f = fixture().await;
    let before = f.revision().await;
    let (http, admin, observer, _provider) = http(&f).await;
    assert_eq!(
        send(&http, "", "GET", "/api/v1/schema-proposals", None, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let draft = draft(&f);
    assert_eq!(
        send(
            &http,
            &observer,
            "POST",
            "/api/v1/schema-proposals",
            Some(&draft),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    for (field, value) in [
        ("state", json!("approved")),
        ("authority_ids", json!(["local-admin"])),
        ("review_evidence", json!([])),
        ("proposer_id", json!(f.observer)),
    ] {
        let mut bad = draft.clone();
        bad[field] = value;
        assert_eq!(
            send(
                &http,
                &admin,
                "POST",
                "/api/v1/schema-proposals",
                Some(&bad),
                &[("idempotency-key", &random_secret())]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let key = random_secret();
    let headers = [("idempotency-key", key.as_str())];
    let (status, created_headers, receipt) = send(
        &http,
        &admin,
        "POST",
        "/api/v1/schema-proposals",
        Some(&draft),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/schema-proposals",
            Some(&draft),
            &headers
        )
        .await
        .2,
        receipt
    );
    let first = receipt["result"]["value"].clone();
    let id = first["id"].as_str().unwrap();
    let revision = first["revision"].as_str().unwrap();
    let path = format!("/api/v1/schema-proposals/{id}");
    assert_eq!(first["state"], "draft");
    assert_eq!(first["review_evidence"], json!([]));
    assert_eq!(first["candidate_bundle"], draft["candidate_bundle"]);
    let receipt_path = created_headers["location"].to_str().unwrap();
    assert_eq!(
        send(&http, &admin, "GET", receipt_path, None, &[]).await.2,
        receipt
    );
    assert_eq!(
        send(&http, &observer, "GET", receipt_path, None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, headers, read) = send(&http, &observer, "GET", &path, None, &[]).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read, first);
    assert_eq!(headers["cache-control"], "no-store");
    let etag = headers["etag"].to_str().unwrap();
    let (status, headers, package) = send(
        &http,
        &observer,
        "GET",
        &format!("{path}/review-package"),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{package}");
    assert!(headers.contains_key("content-disposition"));
    assert_eq!(package["proposal"], first);
    assert_eq!(package["contribution_artifact"], draft["candidate_bundle"]);
    assert!(!package["diff"].as_array().unwrap().is_empty());
    assert_eq!(f.source.calls.load(Ordering::SeqCst), 0);
    // A real native USER may create their own proposal, but cannot edit another author's.
    sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,pers_id_grantee,pers_id_registerer) SELECT nextval('role_assignment_id_seq'),'USER',min(id),$1,$2 FROM spaces")
        .bind(f.observer.parse::<i64>().unwrap()).bind(f.actor.parse::<i64>().unwrap()).execute(&f.native).await.unwrap();
    let owned = create(&http, &observer, &draft).await;
    assert_eq!(owned["result"]["value"]["proposer_id"], f.observer);
    let mut updated = draft.clone();
    updated["title"] = json!("Clearer proposal title");
    assert_eq!(
        send(
            &http,
            &admin,
            "PATCH",
            &path,
            Some(&updated),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "PATCH",
            &path,
            Some(&updated),
            &[("idempotency-key", &random_secret()), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, _, changed) = send(
        &http,
        &admin,
        "PATCH",
        &path,
        Some(&updated),
        &[("idempotency-key", &random_secret()), ("if-match", etag)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{changed}");
    assert_eq!(
        changed["result"]["value"]["candidate_revision"],
        first["candidate_revision"]
    );
    assert_eq!(
        send(
            &http,
            &admin,
            "PATCH",
            &path,
            Some(&updated),
            &[("idempotency-key", &random_secret()), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            &format!("{path}?revision={revision}"),
            None,
            &[]
        )
        .await
        .2,
        first
    );
    for path in [
        format!("{path}?revision={revision}&revision={revision}"),
        format!("{path}/review-package?revision={revision}"),
        "/api/v1/schema-proposals?approved=true".into(),
    ] {
        assert_eq!(
            send(&http, &admin, "GET", &path, None, &[]).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(f.revision().await, before);
    f.close().await;
}

#[tokio::test]
async fn source_review_checks_bind_current_candidate_and_preserve_unavailable_and_historical_facts()
{
    let f = fixture().await;
    let (http, admin, observer, _provider) = http(&f).await;
    let draft = draft(&f);
    let created = create(&http, &admin, &draft).await;
    let first = &created["result"]["value"];
    let id = first["id"].as_str().unwrap();
    let path = format!("/api/v1/schema-proposals/{id}");
    let candidate = f.store.proposal_record(id, None).await.unwrap().candidate;
    *f.source.candidate.lock().unwrap() = Some(candidate);
    let etag = format!("\"{}\"", first["revision"].as_str().unwrap());
    let check = json!({"candidate_revision":first["candidate_revision"],"evidence_uris":[format!("{}/pull/3#pullrequestreview-7",f.authority.repository)]});
    for field in ["decision", "reviewer_id", "verified_at", "authority_id"] {
        let mut bad = check.clone();
        bad[field] = json!("client-supplied");
        assert_eq!(
            send(
                &http,
                &admin,
                "POST",
                &format!("{path}/review-checks"),
                Some(&bad),
                &[("idempotency-key", &random_secret()), ("if-match", &etag)]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let key = random_secret();
    let headers = [
        ("idempotency-key", key.as_str()),
        ("if-match", etag.as_str()),
    ];
    let (status, _, approved) = send(
        &http,
        &admin,
        "POST",
        &format!("{path}/review-checks"),
        Some(&check),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{approved}");
    let approved_value = approved["result"]["value"].clone();
    let approved_revision = approved_value["revision"].as_str().unwrap();
    assert_eq!(approved_value["state"], "approved");
    assert_eq!(
        approved_value["review_evidence"][0]["reviewer_id"],
        "controlled-fixture-maintainer"
    );
    assert_eq!(
        approved_value["review_evidence"][0]["verification_state"],
        "verified"
    );
    let calls = f.source.calls.load(Ordering::SeqCst);
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &format!("{path}/review-checks"),
            Some(&check),
            &headers
        )
        .await
        .2,
        approved
    );
    assert_eq!(f.source.calls.load(Ordering::SeqCst), calls);
    f.source.reject_at.store(1, Ordering::SeqCst);
    let (status, _, unavailable) = send(
        &http,
        &admin,
        "POST",
        &format!("{path}/review-checks"),
        Some(&check),
        &[
            ("idempotency-key", &random_secret()),
            ("if-match", &format!("\"{approved_revision}\"")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{unavailable}");
    assert_ne!(unavailable["result"]["value"]["state"], "approved");
    assert_eq!(
        unavailable["result"]["value"]["review_evidence"][0]["verification_state"],
        "unavailable"
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            &format!("{path}?revision={approved_revision}"),
            None,
            &[]
        )
        .await
        .2,
        approved_value
    );
    let mut changed = draft.clone();
    changed["candidate_bundle"]["definitions"]["propertyDefinitions"][0]["label"]["default"] =
        json!("Another proposed label");
    let latest = unavailable["result"]["value"]["revision"].as_str().unwrap();
    let (status, _, edited) = send(
        &http,
        &admin,
        "PATCH",
        &path,
        Some(&changed),
        &[
            ("idempotency-key", &random_secret()),
            ("if-match", &format!("\"{latest}\"")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{edited}");
    assert_eq!(edited["result"]["value"]["state"], "draft");
    assert_eq!(edited["result"]["value"]["review_evidence"], json!([]));
    let revision = edited["result"]["value"]["revision"].as_str().unwrap();
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            &format!("{path}/review-checks"),
            Some(&check),
            &[
                ("idempotency-key", &random_secret()),
                ("if-match", &format!("\"{revision}\""))
            ]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            &format!("{path}?revision={approved_revision}"),
            None,
            &[]
        )
        .await
        .2,
        approved_value
    );
    f.close().await;
}

#[tokio::test]
async fn proposal_paging_and_retained_receipts_recheck_current_access() {
    let f = fixture().await;
    let (http, admin, observer, _provider) = http(&f).await;
    let draft = draft(&f);
    let a = create(&http, &admin, &draft).await;
    let _b = create(&http, &admin, &draft).await;
    let first = send(
        &http,
        &observer,
        "GET",
        "/api/v1/schema-proposals?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(first.0, StatusCode::OK, "{}", first.2);
    assert_eq!(first.2["page"]["has_more"], true);
    let token = first.2["page"]["next_cursor"].as_str().unwrap();
    let next = format!("/api/v1/schema-proposals?limit=1&cursor={token}");
    let second = send(&http, &observer, "GET", &next, None, &[]).await;
    assert_eq!(second.0, StatusCode::OK, "{}", second.2);
    assert_eq!(second.2["page"]["has_more"], false);
    assert_ne!(first.2["items"][0]["id"], second.2["items"][0]["id"]);
    assert_eq!(
        send(&http, &admin, "GET", &next, None, &[]).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &http,
            &observer,
            "GET",
            &format!("/api/v1/schema-proposals?limit=2&cursor={token}"),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let _c = create(&http, &admin, &draft).await;
    assert_eq!(
        send(&http, &observer, "GET", &next, None, &[]).await.0,
        StatusCode::CONFLICT
    );
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee::text=$1")
        .bind(&f.actor)
        .execute(&f.native)
        .await
        .unwrap();
    let id = a["result"]["value"]["id"].as_str().unwrap();
    for path in [
        "/api/v1/schema-proposals".into(),
        format!("/api/v1/schema-proposals/{id}"),
        format!("/api/v1/schema-proposals/{id}/review-package"),
        format!("/api/v1/operations/{}", a["id"].as_str().unwrap()),
    ] {
        assert_eq!(
            send(&http, &admin, "GET", &path, None, &[]).await.0,
            StatusCode::NOT_FOUND
        );
    }
    f.close().await;
}
