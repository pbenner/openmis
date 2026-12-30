//! Public native file routes authenticate before resolving any storage reference.
use super::*;
#[tokio::test]
async fn file_routes_require_authentication_before_resolving_storage() {
    let fixture = oidc_fixture::Fixture::start().await;
    let app = application(&fixture, true).await;
    for path in [
        "/datasets/unknown/files",
        "/datasets/unknown/files/unknown/content",
    ] {
        assert_eq!(
            call(&app, "GET", path, Value::Null, &[]).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[path = "dataset_files/fixture.rs"]
mod fixture;
use futures_util::StreamExt;
use std::fs;
async fn response(app: &Router, path: &str, bearer: &str) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1{path}"))
                .header("authorization", bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}
fn file<'a>(page: &'a Value, path: &str) -> &'a str {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["logical_path"] == path)
        .unwrap()["id"]
        .as_str()
        .unwrap()
}
#[tokio::test]
async fn native_file_http_pages_ranges_and_streams_preserve_bytes_and_current_access() {
    let oidc = oidc_fixture::Fixture::start().await;
    let db = isolated::create().await;
    let files = fixture::Files::prepare(&db).await;
    let app = files.app(&oidc, &db).await;
    let peer = files.app(&oidc, &db).await;
    let token = compatibility::login(&app, &oidc, &db).await;
    let auth = [("authorization", token.as_str())];
    let list = format!("/datasets/{}/files", files.dss);
    let (status, h, body) = call(&app, "GET", &list, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(h["cache-control"], "no-store");
    assert!(h.contains_key("etag"));
    dto::DatasetFilePage::from_json(std::str::from_utf8(&body).unwrap()).unwrap();
    let page: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(page["storage"]["availability"], "available");
    assert_eq!(page["storage"]["index_available"], true);
    assert!(
        !String::from_utf8_lossy(&body).contains(files.settings.committed_root.to_str().unwrap())
    );
    let fid = file(&page, "original/native.bin");
    let download = format!("/datasets/{}/files/{fid}/content", files.dss);
    let (status, h, bytes) = call(&peer, "GET", &download, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, files.expected);
    assert_eq!(h["content-length"], "25");
    assert_eq!(
        h["x-content-sha256"],
        "94905f9a754e53f3fa0340f5c44c90e9bedd1019c92f12011e260749dadaa4bd"
    );
    let etag = h["etag"].to_str().unwrap();
    for (range, start, end) in [
        ("bytes=2-5", 2, 6),
        ("bytes=20-", 20, 25),
        ("bytes=-4", 21, 25),
        ("bytes=0-100", 0, 25),
    ] {
        let (status, h, bytes) = call(
            &peer,
            "GET",
            &download,
            Value::Null,
            &[auth[0], ("range", range)],
        )
        .await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(bytes, files.expected[start..end]);
        assert_eq!(h["content-range"], format!("bytes {start}-{}/25", end - 1));
        assert_eq!(h["etag"], etag);
    }
    let (status, h, _) = call(
        &peer,
        "GET",
        &download,
        Value::Null,
        &[auth[0], ("range", "bytes=25-")],
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(h["content-range"], "bytes */25");
    assert_eq!(
        call(
            &peer,
            "GET",
            &download,
            Value::Null,
            &[auth[0], ("range", "bytes=x-5")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &peer,
            "GET",
            &download,
            Value::Null,
            &[auth[0], ("range", "bytes=0-1"), ("range", "bytes=2-3")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, _, bytes) = call(
        &peer,
        "GET",
        &download,
        Value::Null,
        &[
            auth[0],
            ("range", "bytes=2-3"),
            ("if-range", "\"old-version\""),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, files.expected);
    let (status, _, bytes) = call(
        &peer,
        "GET",
        &download,
        Value::Null,
        &[auth[0], ("range", "bytes=2-3"), ("if-range", etag)],
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, files.expected[2..4]);
    let held = response(&app, &download, &token).await;
    assert_eq!(held.status(), StatusCode::OK);
    assert_eq!(
        call(&app, "GET", &download, Value::Null, &auth).await.0,
        StatusCode::SERVICE_UNAVAILABLE,
        "Stream budget remains held until the body is dropped"
    );
    drop(held);
    let (status, _, body) = call(&app, "GET", &format!("{list}?limit=2"), Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    let cursor: Value = serde_json::from_slice(&body).unwrap();
    let cursor = cursor["page"]["next_cursor"].as_str().unwrap();
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("{list}?limit=2&cursor={cursor}"),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("{list}?limit=3&cursor={cursor}"),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let afs_list = format!("/datasets/{}/files", files.afs);
    let (status, _, body) = call(&app, "GET", &afs_list, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    let afs: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(afs["storage"]["index_available"], false);
    assert!(afs["items"].as_array().unwrap().iter().all(|e| {
        !e["logical_path"]
            .as_str()
            .unwrap()
            .split('/')
            .any(|p| p == ".afs")
    }));
    let long_id = file(&afs, &files.long_name);
    assert!(files.long_name.len() > 512);
    assert!(long_id.len() < 128);
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("/datasets/{}/files/{long_id}/content", files.afs),
            Value::Null,
            &auth
        )
        .await
        .2,
        b"long native name"
    );
    let empty = format!(
        "/datasets/{}/files/{}/content",
        files.afs,
        file(&afs, "empty.bin")
    );
    let (status, h, body) = call(&peer, "GET", &empty, Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h["content-length"], "0");
    assert!(body.is_empty());
    assert_eq!(
        call(
            &peer,
            "GET",
            &empty,
            Value::Null,
            &[auth[0], ("range", "bytes=0-")]
        )
        .await
        .0,
        StatusCode::RANGE_NOT_SATISFIABLE
    );
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("/datasets/{}/files/{fid}/content", files.afs),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "File IDs bind their dataset"
    );
    let hidden = db
        .store
        .save_file_references(&files.afs, &[".afs/private".into()])
        .await
        .unwrap();
    assert_eq!(
        call(
            &peer,
            "GET",
            &format!("/datasets/{}/files/{}/content", files.afs, hidden[0]),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let afs_download = format!(
        "/datasets/{}/files/{}/content",
        files.afs,
        file(&afs, "reference ü.bin")
    );
    let held = response(&app, &afs_download, &token).await;
    assert_eq!(held.status(), StatusCode::OK);
    fs::write(
        files.afs_root.join("replacement"),
        b"changed committed bytes",
    )
    .unwrap();
    fs::rename(
        files.afs_root.join("replacement"),
        files.afs_root.join("reference ü.bin"),
    )
    .unwrap();
    assert_eq!(
        to_bytes(held.into_body(), 1024).await.unwrap().as_ref(),
        files.expected.as_slice(),
        "The response retains its original inode after logical replacement"
    );
    let large = format!(
        "/datasets/{}/files/{}/content",
        files.afs,
        file(&afs, "large.bin")
    );
    let held = response(&app, &large, &token).await;
    assert_eq!(held.status(), StatusCode::OK);
    let mut stream = held.into_body().into_data_stream();
    assert_eq!(stream.next().await.unwrap().unwrap().len(), 1_048_576);
    fs::write(files.afs_root.join("large.bin"), vec![24_u8; 2_097_153]).unwrap();
    assert!(
        stream.next().await.unwrap().is_err(),
        "In-place changes abort the stream without a false complete body"
    );
    drop(stream);
    let linked:Vec<(String,String)>=sqlx::query_as("SELECT code,data_set_kind::text FROM data_all WHERE data_set_kind IN ('LINK','CONTAINER') AND del_id IS NULL ORDER BY id").fetch_all(&pool("LEGACY_REJECTION_TEST").await).await.unwrap();
    assert_eq!(linked.len(), 2);
    for (id, kind) in linked {
        let (status, _, body) = call(
            &peer,
            "GET",
            &format!("/datasets/{id}/files"),
            Value::Null,
            &auth,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let page: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            page["storage"]["availability"],
            if kind == "LINK" {
                "external"
            } else {
                "container"
            }
        );
        assert_eq!(
            call(
                &peer,
                "GET",
                &format!("/datasets/{id}/files/{fid}/content"),
                Value::Null,
                &auth
            )
            .await
            .0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
    let (status, _, body) = call(&app, "GET", "/auth/session", Value::Null, &auth).await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&body).unwrap();
    let held = response(&app, &download, &token).await;
    assert_eq!(held.status(), StatusCode::OK);
    db.store
        .revoke_session(session["id"].as_str().unwrap())
        .await
        .unwrap();
    assert!(
        to_bytes(held.into_body(), 1024).await.is_err(),
        "Revocation is checked before releasing the next chunk"
    );
    db.admin.close().await;
    db.store.close().await;
}
