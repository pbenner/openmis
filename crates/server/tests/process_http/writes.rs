use super::*;

#[tokio::test]
async fn process_http_preserves_revisions_replays_and_strict_conditional_changes() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    scoped_role(&f, "USER", spaces[0].0, None).await;
    let before = f.revision().await;
    let (http, admin, steward, _provider) = http(&f).await;
    let draft = draft(&f, &spaces[0].1);
    assert_eq!(
        send(&http, "", "GET", "/api/v1/processes", None, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let capabilities = send(&http, &steward, "GET", "/api/v1/capabilities", None, &[])
        .await
        .2;
    for operation in [
        "list_processes",
        "create_process",
        "get_process",
        "update_process",
        "get_process_revision",
        "publish_process",
    ] {
        assert!(
            capabilities["operations"]
                .as_array()
                .unwrap()
                .contains(&json!(operation))
        );
    }
    let key = random_secret();
    let (status, headers, receipt) = send(
        &http,
        &steward,
        "POST",
        "/api/v1/processes",
        Some(&draft),
        &[("idempotency-key", &key)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    assert_eq!(receipt["state"], "completed");
    let location = headers["location"].to_str().unwrap();
    assert_eq!(
        send(&http, &steward, "GET", location, None, &[]).await.2,
        receipt
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "POST",
            "/api/v1/processes",
            Some(&draft),
            &[("idempotency-key", &key)]
        )
        .await
        .2,
        receipt
    );
    let first = receipt["result"]["value"].clone();
    let id = first["id"].as_str().unwrap();
    let revision = first["revision"].as_str().unwrap();
    let path = format!("/api/v1/processes/{id}");
    let (status, headers, current) = send(&http, &steward, "GET", &path, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current, first);
    assert_eq!(headers["cache-control"], "no-store");
    let etag = headers["etag"].to_str().unwrap();
    let mut changed = draft.clone();
    changed["purpose"] = json!("Revised instructions");
    assert_eq!(
        send(
            &http,
            &steward,
            "POST",
            "/api/v1/processes",
            Some(&changed),
            &[("idempotency-key", &key)]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "PATCH",
            &path,
            Some(&changed),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    for supplied in [format!("W/{etag}"), "*".into(), format!("{etag}, {etag}")] {
        assert_eq!(
            send(
                &http,
                &steward,
                "PATCH",
                &path,
                Some(&changed),
                &[
                    ("idempotency-key", &random_secret()),
                    ("if-match", &supplied)
                ]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (status, _, published) = send(
        &http,
        &steward,
        "POST",
        &format!("{path}/publish"),
        Some(&json!({"expected_draft_revision":revision})),
        &[("idempotency-key", &random_secret()), ("if-match", etag)],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{published}");
    let published_revision = published["result"]["value"]["revision"].as_str().unwrap();
    assert_eq!(published["result"]["value"]["state"], "published");
    assert_eq!(
        published["result"]["value"]["published_revision"],
        published_revision
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "PATCH",
            &path,
            Some(&changed),
            &[("idempotency-key", &random_secret()), ("if-match", etag)]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    let published_etag = format!("\"{published_revision}\"");
    assert_eq!(
        send(
            &http,
            &steward,
            "POST",
            &format!("{path}/publish"),
            Some(&json!({"expected_draft_revision":revision})),
            &[
                ("idempotency-key", &random_secret()),
                ("if-match", &published_etag)
            ]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    let update_key = random_secret();
    let update_headers = [
        ("idempotency-key", update_key.as_str()),
        ("if-match", published_etag.as_str()),
    ];
    let (status, _, updated) = send(
        &http,
        &steward,
        "PATCH",
        &path,
        Some(&changed),
        &update_headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{updated}");
    assert_eq!(updated["result"]["value"]["state"], "draft");
    assert_eq!(
        updated["result"]["value"]["published_revision"],
        published_revision
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "PATCH",
            &path,
            Some(&changed),
            &update_headers
        )
        .await
        .2,
        updated
    );
    let old = format!("{path}/revisions/{revision}");
    assert_eq!(send(&http, &steward, "GET", &old, None, &[]).await.2, first);
    assert_eq!(
        send(
            &http,
            &steward,
            "GET",
            &format!("{path}/revisions/{published_revision}"),
            None,
            &[]
        )
        .await
        .2,
        published["result"]["value"]
    );
    for path in [
        format!("{path}?revision={revision}"),
        format!("{old}?limit=2"),
        "/api/v1/processes?limit=1&limit=2".into(),
        "/api/v1/processes?limit=201".into(),
    ] {
        assert_eq!(
            send(&http, &steward, "GET", &path, None, &[]).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    // Permission loss affects fresh writes, historical reads and retained receipts.
    scoped_role(&f, "OBSERVER", spaces[0].0, None).await;
    assert_eq!(
        send(&http, &steward, "GET", &old, None, &[]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "POST",
            "/api/v1/processes",
            Some(&draft),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&http, &admin, "GET", location, None, &[]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        f.revision().await,
        before,
        "workflow edits must not change native metadata"
    );
    f.close().await;
}

#[tokio::test]
async fn pending_proposals_cannot_publish_and_process_inputs_cannot_smuggle_metadata() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    let (http, admin, _observer, _provider) = http(&f).await;
    let before = f.revision().await;
    let draft = draft(&f, &spaces[0].1);
    for (field, value) in [
        ("candidate_bundle", json!(f.bundle)),
        ("approved", json!(true)),
        ("state", json!("published")),
        ("author_id", json!(f.actor)),
    ] {
        let mut bad = draft.clone();
        bad[field] = value;
        assert_eq!(
            send(
                &http,
                &admin,
                "POST",
                "/api/v1/processes",
                Some(&bad),
                &[("idempotency-key", &random_secret())]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let mut cyclic = draft.clone();
    cyclic["steps"][0]["depends_on"] = json!(["receive"]);
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/processes",
            Some(&cyclic),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut unknown = draft.clone();
    unknown["steps"][0]["outputs"][0]["type_code"] = json!("NOT_A_CATALOG_TYPE");
    assert_eq!(
        send(
            &http,
            &admin,
            "POST",
            "/api/v1/processes",
            Some(&unknown),
            &[("idempotency-key", &random_secret())]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let proposal=f.request("create_schema_proposal","schema-proposals",None,json!({"title":"Pending description change","rationale":"Needs source review","base_schema_release_ids":[f.baseline.id()],"candidate_bundle":f.bundle})).await;
    let proposal = f.proposals().submit(proposal, 0).await.unwrap();
    let proposal_id = proposal.result_identity.as_ref().unwrap()["id"]
        .as_str()
        .unwrap();
    let mut pending = draft.clone();
    pending["proposal_ids"] = json!([proposal_id]);
    let receipt = create(&http, &admin, &pending).await;
    let first = &receipt["result"]["value"];
    let id = first["id"].as_str().unwrap();
    let revision = first["revision"].as_str().unwrap();
    let etag = format!("\"{revision}\"");
    let (status, _, error) = send(
        &http,
        &admin,
        "POST",
        &format!("/api/v1/processes/{id}/publish"),
        Some(&json!({"expected_draft_revision":revision})),
        &[("idempotency-key", &random_secret()), ("if-match", &etag)],
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(error["code"], "pending_metadata_proposals");
    assert_eq!(
        send(
            &http,
            &admin,
            "GET",
            &format!("/api/v1/processes/{id}"),
            None,
            &[]
        )
        .await
        .2["state"],
        "draft"
    );
    assert_eq!(f.revision().await, before);
    f.close().await;
}
