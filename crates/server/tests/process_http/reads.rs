use super::*;
#[tokio::test]
async fn process_pages_hide_workspaces_bind_cursors_and_recheck_history_and_receipts() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    scoped_role(&f, "USER", spaces[0].0, None).await;
    let (http, admin, steward, _provider) = http(&f).await;
    let visible = draft(&f, &spaces[0].1);
    let hidden = draft(&f, &spaces[1].1);
    let hidden = create(&http, &admin, &hidden).await;
    let hidden_path = format!(
        "/api/v1/processes/{}",
        hidden["result"]["value"]["id"].as_str().unwrap()
    );
    assert_eq!(
        send(&http, &steward, "GET", &hidden_path, None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let empty = send(
        &http,
        &steward,
        "GET",
        "/api/v1/processes?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(empty.0, StatusCode::OK, "{}", empty.2);
    assert_eq!(empty.2["items"], json!([]));
    assert_eq!(empty.2["page"]["has_more"], false);
    let a = create(&http, &steward, &visible).await;
    let one = send(
        &http,
        &steward,
        "GET",
        "/api/v1/processes?limit=1",
        None,
        &[],
    )
    .await
    .2;
    assert_eq!(one["items"].as_array().unwrap().len(), 1);
    assert_eq!(one["page"]["has_more"], false);
    let b = create(&http, &steward, &visible).await;
    let first = send(
        &http,
        &steward,
        "GET",
        "/api/v1/processes?limit=1",
        None,
        &[],
    )
    .await
    .2;
    assert_eq!(first["page"]["has_more"], true);
    let cursor = first["page"]["next_cursor"].as_str().unwrap();
    let continuation = format!("/api/v1/processes?limit=1&cursor={cursor}");
    let second = send(&http, &steward, "GET", &continuation, None, &[]).await;
    assert_eq!(second.0, StatusCode::OK, "{}", second.2);
    assert_eq!(second.2["page"]["has_more"], false);
    assert_ne!(first["items"][0]["id"], second.2["items"][0]["id"]);
    assert_eq!(
        send(&http, &admin, "GET", &continuation, None, &[]).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "GET",
            &format!("/api/v1/processes?limit=2&cursor={cursor}"),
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
            &admin,
            "GET",
            "/api/v1/processes?limit=200",
            None,
            &[]
        )
        .await
        .2["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // Moving a process revokes its historical disclosures and receipt replay.
    let id = a["result"]["value"]["id"].as_str().unwrap();
    let rev = a["result"]["value"]["revision"].as_str().unwrap();
    let path = format!("/api/v1/processes/{id}");
    let mut moved = visible.clone();
    moved["workspace"]["id"] = json!(spaces[1].1);
    let (status, _, result) = send(
        &http,
        &admin,
        "PATCH",
        &path,
        Some(&moved),
        &[
            ("idempotency-key", &random_secret()),
            ("if-match", &format!("\"{rev}\"")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{result}");
    for path in [
        path.clone(),
        format!("{path}/revisions/{rev}"),
        format!("/api/v1/operations/{}", a["id"].as_str().unwrap()),
    ] {
        assert_eq!(
            send(&http, &steward, "GET", &path, None, &[]).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&http, &admin, "GET", &path, None, &[]).await.0,
            StatusCode::OK
        );
    }
    assert_eq!(
        send(&http, &steward, "GET", &continuation, None, &[])
            .await
            .0,
        StatusCode::CONFLICT
    );
    let page = send(
        &http,
        &steward,
        "GET",
        "/api/v1/processes?limit=1",
        None,
        &[],
    )
    .await
    .2;
    assert_eq!(page["page"]["has_more"], false);
    assert_eq!(page["items"][0]["id"], b["result"]["value"]["id"]);
    // Access only to the new workspace is insufficient for the old revision.
    scoped_role(&f, "USER", spaces[1].0, None).await;
    assert_eq!(
        send(&http, &steward, "GET", &path, None, &[]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "GET",
            &format!("{path}/revisions/{rev}"),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &http,
            &steward,
            "GET",
            &format!("/api/v1/operations/{}", a["id"].as_str().unwrap()),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // An in-flight canonical access publication blocks even a control-only page.
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('native:access',1) ON CONFLICT(resource) DO NOTHING").execute(&f.admin).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES('native:access',$1)").bind(a["id"].as_str().unwrap()).execute(&f.admin).await.unwrap();
    assert_eq!(
        send(&http, &admin, "GET", "/api/v1/processes", None, &[])
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    sqlx::query("DELETE FROM openmis_control.publication_barrier WHERE resource='native:access'")
        .execute(&f.admin)
        .await
        .unwrap();
    f.close().await;
}
