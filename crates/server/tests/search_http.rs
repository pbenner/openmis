//! HTTP search/listing against an isolated native catalog and real sessions.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated native fixture includes mutation helpers."
)]
mod fixture;
#[path = "model_http/support.rs"]
#[allow(
    dead_code,
    reason = "Reuse controlled sessions and provider discovery."
)]
mod support;
use openmis_compatibility::openbis_7_0::records::{ReadSettings, index::IndexSource};
use openmis_coordination::search::Readiness;
use openmis_server::{
    http::{ServiceState, app},
    search::{
        SearchServices,
        projection::{ProjectionReader, ProjectionWorker},
    },
    services::records::RecordServices,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::send;

async fn ready(worker: &ProjectionWorker, store: &openmis_coordination::control::ControlStore) {
    for _ in 0..512 {
        worker.tick().await.unwrap();
        if matches!(store.search_readiness().await.unwrap(), Readiness::Ready(_)) {
            return;
        }
    }
    panic!("bounded fixture rebuild must finish");
}
#[tokio::test]
async fn search_and_listing_share_strict_queries_bound_cursors_and_explicit_readiness() {
    let f = fixture::fixture().await;
    let (mut state, _queue, admin, observer, _provider) =
        support::state_with_limits(&f, 65536, 30).await;
    readiness(&app(state.clone()), &admin, "unavailable").await;
    let records = Arc::new(
        RecordServices::new(
            f.native.clone(),
            f.access.clone(),
            f.publication.clone(),
            f.store.clone(),
            ReadSettings {
                max_page_size: 200,
                max_scan: 4096,
                max_native_bytes: fixture::BUDGET,
                deadline: Duration::from_secs(30),
            },
        )
        .unwrap(),
    );
    let reader = ProjectionReader::new(
        f.store.clone(),
        f.publication.clone(),
        f.access.clone(),
        records.clone(),
        4096,
        fixture::BUDGET,
        Duration::from_secs(30),
    )
    .unwrap();
    let service = SearchServices::new(
        f.store.clone(),
        f.store.installation().await.unwrap().unwrap().id,
        reader,
    )
    .unwrap();
    ServiceState::attach_records(&mut state, records).unwrap();
    ServiceState::attach_search(&mut state, service).unwrap();
    let http = app(state);
    let worker = ProjectionWorker::new(
        f.store.clone(),
        IndexSource::new(
            f.native.clone(),
            f.publication.clone(),
            fixture::BUDGET,
            Duration::from_secs(30),
        )
        .unwrap(),
        32,
        60,
    )
    .unwrap();
    let body = json!({"kinds":["objects"],"limit":1});
    readiness(&http, &admin, "rebuilding").await;
    assert_eq!(
        send(&http, "", "POST", "/api/v1/search", Some(&body), &[])
            .await
            .0,
        401
    );
    let (status, _, page) = send(&http, &admin, "POST", "/api/v1/search", Some(&body), &[]).await;
    assert_eq!(status, 200);
    assert_eq!(page["page"]["index_status"], "rebuilding");
    assert_eq!(page["items"], json!([]));
    ready(&worker, &f.store).await;
    readiness(&http, &admin, "ready").await;
    let before_idle = f.store.search_readiness().await.unwrap();
    worker.tick().await.unwrap();
    assert_eq!(f.store.search_readiness().await.unwrap(), before_idle);
    let (status, headers, first) =
        send(&http, &admin, "POST", "/api/v1/search", Some(&body), &[]).await;
    assert_eq!(status, 200, "{first}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(first["page"]["index_status"], "ready");
    assert!(first["page"]["index_generation"].is_string());
    assert!(first["items"].as_array().unwrap().len() == 1);
    let cursor = first["page"]["next_cursor"]
        .as_str()
        .expect("fixture has multiple objects");
    let mut next = body.clone();
    next["cursor"] = json!(cursor);
    let (status, _, second) = send(&http, &admin, "POST", "/api/v1/search", Some(&next), &[]).await;
    assert_eq!(status, 200);
    assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
    assert_eq!(
        send(&http, &observer, "POST", "/api/v1/search", Some(&next), &[])
            .await
            .0,
        400
    );
    let mut changed = next.clone();
    changed["limit"] = json!(2);
    assert_eq!(
        send(&http, &admin, "POST", "/api/v1/search", Some(&changed), &[])
            .await
            .0,
        400
    );
    let filter = json!({"kind":"predicate","field":"code","operator":"eq","value":{"kind":"text","value":first["items"][0]["code"]}});
    let filtered = json!({"kinds":["objects"],"filter":filter});
    let (status, _, searched) = send(
        &http,
        &admin,
        "POST",
        "/api/v1/search",
        Some(&filtered),
        &[],
    )
    .await;
    assert_eq!(status, 200);
    let parameters = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("filters", &filter.to_string())
        .append_pair("sort", r#"[{"field":"id","direction":"asc"}]"#)
        .finish();
    let (status, _, listed) = send(
        &http,
        &admin,
        "GET",
        &format!("/api/v1/entities/objects?{parameters}"),
        None,
        &[],
    )
    .await;
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed["items"], searched["items"]);
    for invalid in [
        json!({"filter":{"kind":"predicate","field":"unknown","operator":"is_set"}}),
        json!({"filter":{"kind":"predicate","field":"property:UNKNOWN","operator":"is_set"}}),
        json!({"filter":{"kind":"predicate","field":"code","operator":"lt","value":{"kind":"text","value":"x"}}}),
        json!({"sort":[{"field":"id","direction":"asc"},{"field":"id","direction":"desc"}]}),
        json!({"unexpected":true}),
    ] {
        assert_eq!(
            send(&http, &admin, "POST", "/api/v1/search", Some(&invalid), &[])
                .await
                .0,
            422,
            "{invalid}"
        );
    }
    assert_eq!(
        send(
            &http,
            &admin,
            "GET",
            "/api/v1/entities/objects?filters=bad",
            None,
            &[]
        )
        .await
        .0,
        422
    );
    assert_eq!(
        send(
            &http,
            &admin,
            "GET",
            "/api/v1/entities/objects?limit=1&limit=2",
            None,
            &[]
        )
        .await
        .0,
        400
    );
    let empty = json!({"query":"no-native-record-has-this-unique-text-5d38"});
    let (status, _, empty) = send(&http, &admin, "POST", "/api/v1/search", Some(&empty), &[]).await;
    assert_eq!(status, 200);
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["page"]["index_status"], "ready");
    let mut lease = f.store.search_claim(60).await.unwrap();
    f.store.search_restart(&mut lease, &[]).await.unwrap();
    f.store.search_release(lease).await.unwrap();
    readiness(&http, &admin, "rebuilding").await;
    assert_eq!(
        send(&http, &admin, "POST", "/api/v1/search", Some(&next), &[])
            .await
            .0,
        409
    );
    assert_eq!(
        send(&http, &observer, "POST", "/api/v1/search", Some(&next), &[])
            .await
            .0,
        400
    );
    let (status, _, direct) = send(
        &http,
        &admin,
        "GET",
        &format!(
            "/api/v1/entities/objects/{}",
            first["items"][0]["id"].as_str().unwrap()
        ),
        None,
        &[],
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(direct["id"], first["items"][0]["id"]);
    ready(&worker, &f.store).await;
    let (status, _, stale) = send(&http, &admin, "POST", "/api/v1/search", Some(&next), &[]).await;
    assert_eq!(status, 409);
    assert_eq!(stale["code"], "stale_cursor");
    sqlx::query(
        "UPDATE openmis_control.installation SET active_family='openbis',mode='read_only',epoch=2",
    )
    .execute(&f.admin)
    .await
    .unwrap();
    let (status, _, offline) =
        send(&http, &admin, "POST", "/api/v1/search", Some(&body), &[]).await;
    assert_eq!(status, 200);
    assert_eq!(offline["page"]["index_status"], "unavailable");
    assert_eq!(offline["items"], Value::Array(vec![]));
    readiness(&http, &admin, "unavailable").await;
    f.store.close().await;
    f.admin.close().await;
    f.native.close().await;
}

async fn readiness(http: &axum::Router, token: &str, expected: &str) {
    let (status, _, value) = send(http, token, "GET", "/api/v1/capabilities", None, &[]).await;
    assert_eq!(status, 200);
    assert_eq!(value["search_index_state"], expected);
}
