//! Disposable copy of the real native 7.0.0 catalog; no shared native writer.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated native fixture also has mutation helpers."
)]
mod fixture;
use openmis_compatibility::openbis_7_0::records::{ReadSettings, RecordKind, index::IndexSource};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    publication::{Publication, ReadLimits},
    search::Readiness,
};
use openmis_domain::search::{Kind, Scalar, Value, ValueType};
use openmis_server::{
    search::{
        PreparedQuery,
        projection::{ProjectionReader, ProjectionWorker},
    },
    services::records::{PageRequest, RecordServices},
};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[tokio::test]
async fn native_projection_is_complete_only_after_scan_and_rechecks_canonical_permissions_and_predicates()
 {
    let f = fixture::fixture().await;
    let source = IndexSource::new(
        f.native.clone(),
        f.publication.clone(),
        fixture::BUDGET,
        Duration::from_secs(30),
    )
    .unwrap();
    let worker = ProjectionWorker::new(f.store.clone(), source, 32, 60).unwrap();
    assert_eq!(
        f.store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    let mut stamp = None;
    for _ in 0..512 {
        worker.tick().await.unwrap();
        if let Readiness::Ready(value) = f.store.search_readiness().await.unwrap() {
            stamp = Some(value);
            break;
        }
    }
    let stamp = stamp.expect("bounded fixture scan must finish");
    let schema = f.store.search_schema(&stamp).await.unwrap();
    // A configured single active request must be able to read a whole page,
    // including the visibility and dependency checks of each candidate.
    let publication = Publication::new(
        f.store.clone(),
        ReadLimits {
            max_resources: 64,
            max_response_bytes: fixture::BUDGET,
            max_active_reads: 1,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(30),
        },
    )
    .unwrap();
    let records = Arc::new(
        RecordServices::new(
            f.native.clone(),
            f.access.clone(),
            publication.clone(),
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
        publication,
        f.access.clone(),
        records.clone(),
        4096,
        fixture::BUDGET,
        Duration::from_secs(30),
    )
    .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let request = dto::SearchRequest::from_json(r#"{"kinds":["objects"],"limit":2}"#).unwrap();
    let query = PreparedQuery::new(&request, &schema).unwrap();
    for actor in [&f.actor, &f.observer] {
        let mut actual = Vec::new();
        let mut after = None;
        loop {
            let page = reader
                .page(actor, now, &stamp, &query, &schema, after.as_ref())
                .await
                .unwrap();
            actual.extend(page.items.into_iter().map(|v| v.id.0));
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        let mut expected = Vec::new();
        let mut cursor = None;
        loop {
            let page = records
                .entities(
                    actor,
                    now,
                    RecordKind::Objects,
                    PageRequest { limit: 200, cursor },
                )
                .await
                .unwrap();
            expected.extend(page.value.items.into_iter().map(|v| v.id.0));
            cursor = match page.value.page.next_cursor {
                openmis_contracts::values::Nullable::Value(v) => Some(v),
                _ => None,
            };
            if cursor.is_none() {
                break;
            }
        }
        expected.sort();
        assert_eq!(actual, expected);
        assert!(!expected.is_empty());
    }
    // Poison a private projected code. The canonical predicate must exclude it;
    // no native record is modified and no fake projection value is returned.
    let fake = "projection-only-untrue-code";
    let encoded = ValueType::single(Kind::Text)
        .equality_key(&Value::Scalar(Scalar::Text(fake.into())))
        .unwrap();
    sqlx::query("UPDATE openmis_control.search_field SET equality_key=$1,text_value=$2 WHERE generation=$3 AND field='code'").bind(encoded).bind(fake.as_bytes()).bind(&stamp.generation).execute(&f.admin).await.unwrap();
    let request=dto::SearchRequest::from_json(&json!({"kinds":["objects"],"filter":{"kind":"predicate","field":"code","operator":"eq","value":{"kind":"text","value":fake}}}).to_string()).unwrap();
    let fake_query = PreparedQuery::new(&request, &schema).unwrap();
    assert!(
        reader
            .page(&f.actor, now, &stamp, &fake_query, &schema, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    sqlx::query("UPDATE persons SET is_active=false WHERE id::text=$1")
        .bind(&f.observer)
        .execute(&f.native)
        .await
        .unwrap();
    assert!(
        reader
            .page(&f.observer, now, &stamp, &query, &schema, None)
            .await
            .is_err()
    );
    assert_eq!(
        f.store.search_readiness().await.unwrap(),
        Readiness::Ready(stamp.clone())
    );
    // Controlled publication event on this disposable native copy exercises the
    // worker's delta read. Full coordinator/handover evidence remains separate.
    let first = reader
        .page(&f.actor, now, &stamp, &query, &schema, None)
        .await
        .unwrap()
        .items
        .remove(0);
    let code = "SEARCH_PROJECTION_UPDATED";
    sqlx::query("UPDATE samples_all SET code=$1 WHERE perm_id=$2")
        .bind(code)
        .bind(&first.id.0)
        .execute(&f.native)
        .await
        .unwrap();
    let scopes = json!([
        format!("record:objects:{}:{}", first.id.0.len(), first.id.0),
        "records:objects"
    ]);
    sqlx::query("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,operation_id,target,allocated_ids,targets,owner_epoch,state,publication_scopes,decision,result_body,result_identity,completed_at) SELECT 'projection-native-copy-completed-1',id,$1,'projection-native-copy-completed-1',decode(repeat('00',32),'hex'),'fixture','fixture','[]','[]',1,'completed',$2,'commit','{}','{}',clock_timestamp() FROM openmis_control.installation WHERE singleton").bind(&f.actor).bind(scopes).execute(&f.admin).await.unwrap();
    assert_eq!(
        f.store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    worker.tick().await.unwrap();
    let Readiness::Ready(updated) = f.store.search_readiness().await.unwrap() else {
        panic!("delta publication must drain")
    };
    assert_eq!(stamp.generation, updated.generation);
    let request=dto::SearchRequest::from_json(&json!({"kinds":["objects"],"filter":{"kind":"predicate","field":"code","operator":"eq","value":{"kind":"text","value":code}}}).to_string()).unwrap();
    let updated_query = PreparedQuery::new(&request, &schema).unwrap();
    let page = reader
        .page(&f.actor, now, &updated, &updated_query, &schema, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, first.id);

    // Controlled deletion events for absent objects overflow the 32-record
    // batch by one. The second tick must drain the remainder incrementally.
    sqlx::query(
        "INSERT INTO openmis_control.operation(
            id,installation_id,principal,idempotency_key,request_digest,operation_id,
            target,allocated_ids,targets,owner_epoch,state,publication_scopes,
            decision,result_body,result_identity,completed_at)
         SELECT 'projection-burst-'||n,id,$1,'projection-native-burst-'||n,
            decode(repeat('00',32),'hex'),'fixture','fixture','[]','[]',1,'completed',
            jsonb_build_array('record:objects:10:missing-'||n, 'records:objects'),
            'commit','{}','{}',clock_timestamp()
         FROM openmis_control.installation CROSS JOIN generate_series(10,42) AS n
         WHERE singleton",
    )
    .bind(&f.actor)
    .execute(&f.admin)
    .await
    .unwrap();
    worker.tick().await.unwrap();
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.search_pending")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert_eq!(remaining, 1);
    assert_eq!(
        f.store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    worker.tick().await.unwrap();
    let Readiness::Ready(drained) = f.store.search_readiness().await.unwrap() else {
        panic!("the remaining deletion must drain without a new scan")
    };
    assert_eq!(drained.generation, updated.generation);
    f.store.close().await;
    f.admin.close().await;
    f.native.close().await;
}
