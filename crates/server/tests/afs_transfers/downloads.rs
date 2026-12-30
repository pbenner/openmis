//! Native file bytes, HTTP range semantics and authorization during streaming.
use super::views::support;
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
    response::Response,
};
use futures_util::StreamExt;
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_server::{
    http::{ServiceState, app},
    services::{
        entity_files::{EntityFileServices, FileBrowse},
        records::PageRequest,
    },
};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

async fn request(
    http: &axum::Router,
    token: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> Response {
    let mut request = Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {token}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    http.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}
#[tokio::test]
async fn downloads_pin_bytes_handle_ranges_and_stop_on_revoked_access() {
    let env = setup::Environment::with_limits(Arc::new(|| 1002), 4_194_304).await;
    let content: Vec<u8> = (0..2097153).map(|i| (i % 251) as u8).collect();
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, operation, upload) = env
        .upload(
            "download-views",
            target,
            &[("file ü.bin", &content), ("empty.bin", b"")],
        )
        .await;
    let mutation = env.worker.prepare(operation.clone(), upload).await.unwrap();
    let proof = env.execute(operation, mutation, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let service = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
    let owner = Owner {
        kind: openmis_domain::entities::mutations::RecordClass::Object,
        id: env.owner.clone(),
    };
    let page = service
        .list(
            &env.f.actor,
            1002,
            &owner,
            FileBrowse {
                parent_id: None,
                trashed: false,
                page: PageRequest {
                    limit: 50,
                    cursor: None,
                },
            },
        )
        .await
        .unwrap();
    let file = page
        .value
        .items
        .iter()
        .find(|f| f.name == "file ü.bin")
        .unwrap();
    let empty = page
        .value
        .items
        .iter()
        .find(|f| f.name == "empty.bin")
        .unwrap();
    let first = service
        .download(&env.f.actor, 1002, &file.id.0, Some(&file.version.0))
        .await
        .unwrap();
    let second = service
        .download(&env.f.actor, 1002, &file.id.0, None)
        .await
        .unwrap();
    assert!(matches!(
        service.download(&env.f.actor, 1002, &file.id.0, None).await,
        Err(StorageError::Capacity)
    ));
    drop((first, second));
    assert!(matches!(
        service
            .download(&env.f.actor, 1002, &file.id.0, Some("stale-version"))
            .await,
        Err(StorageError::Unavailable)
    ));
    let (mut state, _, admin, observer, _provider) =
        support::state_with_limits(&env.f, 65536, 30).await;
    ServiceState::attach_entity_files(&mut state, service).unwrap();
    let http = app(state);
    let route = format!(
        "/api/v1/entity-files/{}/content?version={}",
        file.id.0, file.version.0
    );
    let response = request(&http, &admin, &route, &[]).await;
    assert_eq!(response.status(), 200);
    let etag = response.headers()["etag"].to_str().unwrap().to_owned();
    assert_eq!(
        response.headers()["x-content-sha256"],
        format!("{:x}", Sha256::digest(&content))
    );
    assert_eq!(
        response.headers()["content-length"],
        content.len().to_string()
    );
    assert_eq!(
        to_bytes(response.into_body(), 3_145_728)
            .await
            .unwrap()
            .as_ref(),
        content
    );
    for (range, start, end) in [
        ("bytes=1-7", 1, 8),
        ("bytes=2097151-", 2097151, 2097153),
        ("bytes=-3", 2097150, 2097153),
    ] {
        let response = request(
            &http,
            &admin,
            &route,
            &[("range", range), ("if-range", &etag)],
        )
        .await;
        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers()["content-range"],
            format!("bytes {start}-{}/2097153", end - 1)
        );
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(
            to_bytes(response.into_body(), 3_145_728)
                .await
                .unwrap()
                .as_ref(),
            &content[start..end]
        );
    }
    let response = request(
        &http,
        &admin,
        &route,
        &[("range", "bytes=0-2"), ("if-range", "\"old\"")],
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        to_bytes(response.into_body(), 3_145_728)
            .await
            .unwrap()
            .as_ref(),
        content
    );
    for range in ["bytes=2097153-", "bytes=0-1,4-5"] {
        let response = request(&http, &admin, &route, &[("range", range)]).await;
        assert_eq!(response.status(), 416);
        assert_eq!(response.headers()["content-range"], "bytes */2097153");
    }
    assert_eq!(
        request(&http, &admin, &route, &[("range", "invalid")])
            .await
            .status(),
        400
    );
    assert_eq!(request(&http, "invalid", &route, &[]).await.status(), 401);
    let empty_route = format!("/api/v1/entity-files/{}/content", empty.id.0);
    let response = request(&http, &admin, &empty_route, &[]).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-length"], "0");
    assert!(to_bytes(response.into_body(), 1).await.unwrap().is_empty());
    assert_eq!(
        request(&http, &admin, &empty_route, &[("range", "bytes=0-")])
            .await
            .status(),
        416
    );
    let response = request(&http, &observer, &route, &[]).await;
    assert_eq!(response.status(), 200);
    let mut body = response.into_body().into_data_stream();
    let first = body.next().await.unwrap().unwrap();
    assert_eq!(first.len(), 1_048_576);
    assert_eq!(first.as_ref(), &content[..first.len()]);
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee=$1")
        .bind(env.f.observer.parse::<i64>().unwrap())
        .execute(&env.f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id=$1")
        .bind(env.f.observer.parse::<i64>().unwrap())
        .execute(&env.f.native)
        .await
        .unwrap();
    assert!(body.next().await.unwrap().is_err());
    drop(body);
    assert_eq!(request(&http, &observer, &route, &[]).await.status(), 404);
    let opened = env
        .reads
        .download_current(&env.f.actor, 1003, &file.id.0, None)
        .await
        .unwrap();
    let location = env
        .reads
        .owner_view(&env.f.actor, 1003, &owner)
        .await
        .unwrap()
        .owner
        .location
        .unwrap();
    let physical = env
        .storage
        .committed_root
        .join(&location.relative_directory)
        .join("file ü.bin");
    let held = env.storage.state_root.join("retained-test-file");
    fs::rename(&physical, &held).unwrap();
    fs::write(&physical, b"replacement bytes").unwrap();
    let mut pinned = opened.pinned;
    assert_eq!(pinned.read_chunk(0, 8).await.unwrap(), &content[..8]);
    fs::write(&held, b"unexpected in-place change").unwrap();
    assert!(pinned.read_chunk(0, 8).await.is_err());
    drop(pinned);
    drop(http);
    env.close().await;
}
