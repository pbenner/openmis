use super::*;
use crate::model_fixture as fixture;
#[path = "../../model_http/support.rs"]
#[allow(
    dead_code,
    reason = "Shared HTTP fixture includes unrelated management helpers."
)]
mod support;
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_contracts::{Wire, values::Nullable};
use openmis_server::{
    http::{ServiceState, app},
    services::{files::AfsReadServices, records::PageRequest, snapshots::SnapshotServices},
};
use std::time::Duration;

fn page(cursor: Option<String>) -> PageRequest {
    PageRequest { limit: 1, cursor }
}
pub async fn run(f: &model_fixture::Fixture, reads: Arc<AfsReadServices>, owner: &str) {
    let service =
        SnapshotServices::new(f.store.clone(), reads.clone(), 2, Duration::from_secs(10)).unwrap();
    let now = chrono::Utc::now().timestamp();
    let owner = Owner {
        kind: RecordClass::Object,
        id: owner.into(),
    };
    let first = service
        .list(&f.actor, now, &owner, page(None))
        .await
        .unwrap();
    assert_eq!(first.value.items.len(), 1);
    let snapshot = &first.value.items[0];
    assert_eq!(snapshot.id.0, "captured-group-false");
    assert_eq!(snapshot.file_count.0, "1");
    assert_eq!(snapshot.label, "Before analysis ü");
    let detail = service.get(&f.actor, now, &snapshot.id.0).await.unwrap();
    assert_eq!(detail.value.to_json().unwrap(), snapshot.to_json().unwrap());
    assert_eq!(detail.revision, snapshot.revision.0);
    let Nullable::Value(cursor) = first.value.page.next_cursor else {
        panic!("second group");
    };
    let second = service
        .list(&f.actor, now, &owner, page(Some(cursor.clone())))
        .await
        .unwrap();
    assert_eq!(second.value.items.len(), 1);
    assert_eq!(second.value.items[0].id.0, "captured-group-false-1");
    assert!(!second.value.page.has_more);
    assert!(matches!(
        service
            .list("unknown", now, &owner, page(Some(cursor.clone())))
            .await,
        Err(StorageError::NotFound)
    ));
    assert!(
        service
            .list(
                &f.actor,
                now,
                &owner,
                PageRequest {
                    limit: 2,
                    cursor: Some(cursor)
                }
            )
            .await
            .is_err()
    );
    let entries = service
        .entries(&f.actor, now, &snapshot.id.0, page(None))
        .await
        .unwrap();
    assert_eq!(entries.revision, snapshot.revision.0);
    assert_eq!(entries.value.items[0].logical_path, "/folder/file");
    assert!(!entries.value.page.has_more);
    let serialized = entries.value.to_json().unwrap();
    for private in [
        "storage_reference",
        "owner_root",
        "afs-storage",
        ".afs.snapshots",
        "inode",
        "digest",
    ] {
        assert!(!serialized.contains(private));
    }
    assert!(matches!(
        service.get(&f.actor, now, "captured-group-true-2").await,
        Err(StorageError::NotFound)
    ));
    let (mut state, _, admin, observer, _provider) = support::state_with_limits(f, 65536, 30).await;
    ServiceState::attach_snapshots(&mut state, service).unwrap();
    ServiceState::attach_entity_files(
        &mut state,
        openmis_server::services::entity_files::EntityFileServices::new(f.store.clone(), reads, 2)
            .unwrap(),
    )
    .unwrap();
    let http = app(state);
    let route = format!("/api/v1/entities/objects/{}/snapshots", owner.id);
    assert_eq!(
        support::send(&http, "", "GET", &route, None, &[]).await.0,
        401
    );
    let (status, headers, body) =
        support::send(&http, &admin, "GET", &format!("{route}?limit=1"), None, &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body["items"][0]["id"], snapshot.id.0);
    let detail_route = format!("/api/v1/snapshots/{}", snapshot.id.0);
    let (status, headers, body) =
        support::send(&http, &admin, "GET", &detail_route, None, &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["etag"], format!("\"{}\"", snapshot.revision.0));
    let (status, headers, body) = support::send(
        &http,
        &admin,
        "GET",
        &format!("{detail_route}/entries?limit=1"),
        None,
        &[],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["etag"], format!("\"{}\"", snapshot.revision.0));
    assert_eq!(body["items"][0]["logical_path"], "/folder/file");
    let version = &entries.value.items[0];
    let content_route = format!(
        "/api/v1/entity-files/{}/content?version={}",
        version.file_id.0, version.file_version.0
    );
    use tower::ServiceExt;
    let response = http
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri(&content_route)
                .header("authorization", format!("Bearer {admin}"))
                .header("range", "bytes=0-10")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(
        axum::body::to_bytes(response.into_body(), 65536)
            .await
            .unwrap()
            .as_ref(),
        b"coordinated"
    );
    assert_eq!(
        support::send(
            &http,
            &admin,
            "GET",
            &format!("{detail_route}?limit=1"),
            None,
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        support::send(&http, &observer, "GET", &detail_route, None, &[])
            .await
            .0,
        200
    );
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee=$1")
        .bind(f.observer.parse::<i64>().unwrap())
        .execute(&f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id=$1")
        .bind(f.observer.parse::<i64>().unwrap())
        .execute(&f.native)
        .await
        .unwrap();
    for path in [&route, &detail_route, &format!("{detail_route}/entries")] {
        assert_eq!(
            support::send(&http, &observer, "GET", path, None, &[])
                .await
                .0,
            404
        );
    }
}
