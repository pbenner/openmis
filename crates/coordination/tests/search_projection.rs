//! Actual isolated control PostgreSQL tests, without a native writer or a claim
//! of native search qualification. Owner SQL seeds synthetic publication events.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    search::{Batch, CandidateQuery, Document, Readiness, SearchError},
};
use openmis_domain::search::*;
use serde_json::json;
use sqlx::{ConnectOptions, PgPool};
use std::collections::BTreeMap;

async fn serial_page_reads(store: &ControlStore) {
    use openmis_compatibility::openbis_7_0::records::{ReadBarrier, ReadError};
    use openmis_coordination::publication::{Publication, ReadLimits};
    use std::time::Duration;

    let limits = ReadLimits {
        max_active_reads: 1,
        max_resources: 8,
        max_response_bytes: 4096,
        max_wait: Duration::ZERO,
        poll_interval: Duration::from_millis(10),
        deadline: Duration::from_secs(5),
    };
    let publication = Publication::new(store.clone(), limits).unwrap();
    let resources = || vec!["record:objects:1:a".to_owned()];
    let mut page = publication.enter(resources()).await.unwrap();
    {
        let reader = page.serial_reads(&publication).unwrap();
        let item = reader.enter(resources()).await.unwrap();
        assert!(matches!(
            reader.enter(resources()).await,
            Err(ReadError::Capacity)
        ));
        assert!(matches!(
            publication.enter(resources()).await,
            Err(ReadError::Capacity)
        ));
        reader.finish(item).await.unwrap();
        let next = reader.enter(resources()).await.unwrap();
        reader.finish(next).await.unwrap();
    }
    let other = Publication::new(store.clone(), limits).unwrap();
    assert!(matches!(
        page.serial_reads(&other),
        Err(ReadError::Unavailable)
    ));
    publication.finish(page).await.unwrap();
    let next = publication.enter(resources()).await.unwrap();
    publication.finish(next).await.unwrap();
}

fn configuration(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Explicit isolated search fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
fn schema() -> Schema {
    Schema::new(BTreeMap::from([
        ("N".into(), ValueType::single(Kind::Real)),
        ("R".into(), ValueType::single(Kind::Object)),
        ("T".into(), ValueType::single(Kind::Text)),
        ("J".into(), ValueType::single(Kind::Json)),
        (
            "A".into(),
            ValueType::array(Kind::Integer, Multiplicity::UnorderedSet),
        ),
    ]))
    .unwrap()
}
fn doc(id: &str, n: Option<Value>) -> Document {
    let mut fields = BTreeMap::from([
        (
            Field::Property("T".into()),
            Value::Scalar(Scalar::Text("Größe · 測定\0".into())),
        ),
        (
            Field::Property("R".into()),
            Value::Scalar(Scalar::Object("private-target".into())),
        ),
        (
            Field::Property("J".into()),
            Value::Scalar(Scalar::Json(
                serde_json::from_str(r#"{"large":9007199254740993,"n":1.0,"s":"\u0000"}"#).unwrap(),
            )),
        ),
        (
            Field::Property("A".into()),
            Value::Array {
                element_kind: Kind::Integer,
                values: vec![
                    Scalar::Integer(Number::integer("2").unwrap()),
                    Scalar::Integer(Number::integer("1").unwrap()),
                ],
            },
        ),
    ]);
    if let Some(n) = n {
        fields.insert(Field::Property("N".into()), n);
    }
    Document {
        record: Record::new(id.into(), "objects".into(), fields).unwrap(),
        source_revision: format!("revision:{id}"),
    }
}
fn real(n: &str) -> Value {
    Value::Scalar(Scalar::Real(Real::parse(n).unwrap()))
}
async fn event(c: &PgPool, id: &str) -> sqlx::postgres::PgQueryResult {
    sqlx::query("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,operation_id,target,allocated_ids,targets,owner_epoch,state,publication_scopes) VALUES($1,'search-fixture','actor',$1,decode(repeat('00',32),'hex'),'fixture','record:objects:1:a','[]','[]',1,'accepted','[\"record:objects:1:a\",\"records:objects\"]')").bind(id).execute(c).await.unwrap()
}
const COMPLETE: &str = "UPDATE openmis_control.operation SET state='completed',decision='commit',completed_at=clock_timestamp(),result_identity='{}',result_body='{}' WHERE id=$1";

#[tokio::test]
async fn projection_keys_publication_queue_leases_and_generation_readiness() {
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(
        &configuration("CONTROL_MIGRATION_TEST"),
        runtime.expected_role(),
    )
    .await
    .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation("search-fixture", json!({"isolated_control_fixture":true}))
        .await
        .unwrap();
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL")
            .unwrap()
            .parse()
            .unwrap();
    let owner = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Unavailable
    );
    sqlx::query(
        "UPDATE openmis_control.installation SET active_family='openmis',epoch=1,mode='enabled'",
    )
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    serial_page_reads(&store).await;
    let mut lease = store.search_claim(60).await.unwrap();
    let stale = lease.clone();
    assert!(matches!(
        store.search_claim(60).await,
        Err(SearchError::Busy)
    ));
    let schema = schema();
    let documents = vec![
        doc("missing", None),
        doc("null", Some(Value::Null)),
        doc("negative", Some(real("-Infinity"))),
        doc("a", Some(real("9007199254740992"))),
        doc("b", Some(real("9007199254740993"))),
        doc("c", Some(real("9007199254740993"))),
        doc("infinity", Some(real("Infinity"))),
        doc("nan", Some(real("NaN"))),
    ];
    store
        .search_apply(
            &mut lease,
            Batch {
                upserts: &documents,
                deletes: &[],
                acknowledged: &[],
                checkpoint: None,
                scan_complete: true,
                schema: &schema,
            },
            60,
        )
        .await
        .unwrap();
    assert_eq!(store.search_release(stale).await, Err(SearchError::Stale));
    let Readiness::Ready(stamp) = store.search_readiness().await.unwrap() else {
        panic!("scan complete")
    };
    let sorts = [Direction::Asc, Direction::Desc];
    let kinds = vec!["objects".into()];
    let Readiness::Ready(by_id) = store.search_readiness_for(&[]).await.unwrap() else {
        panic!("typed query should be ready")
    };
    for direction in sorts {
        let sort = SortPlan::compile(
            vec![SortTerm {
                field: Field::Property("N".into()),
                direction,
            }],
            &schema,
        )
        .unwrap();
        let mut expected = documents.iter().map(|d| &d.record).collect::<Vec<_>>();
        expected.sort_by(|a, b| sort.compare(a, b).unwrap());
        let mut actual = Vec::new();
        let mut after = None;
        loop {
            let rows = store
                .search_candidates(
                    &stamp,
                    CandidateQuery {
                        kinds: &kinds,
                        filter: None,
                        sort: &sort,
                        query: None,
                        after: after.as_ref(),
                        limit: 2,
                    },
                )
                .await
                .unwrap();
            if rows.is_empty() {
                break;
            }
            actual.extend(rows.iter().map(|r| r.id.clone()));
            let last = rows.last().unwrap();
            after = Some(
                store
                    .search_anchor(&stamp, &sort, &last.kind, &last.id, &last.source_revision)
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(
            actual,
            expected.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
        );
        assert_eq!(
            store
                .search_anchor(&stamp, &sort, "objects", "a", "wrong")
                .await,
            Err(SearchError::Stale)
        );
    }
    let sort = SortPlan::compile(vec![], &schema).unwrap();
    let predicate = |code: &str, operator, operand| {
        Expression::Predicate(Predicate {
            field: Field::Property(code.into()),
            operator,
            operand,
        })
    };
    // The first ID-ordered range page may be limited before materializing
    // record and sort keys. Its cursor must still continue in the same order
    // as canonical evaluation, including ties, missing values and nulls.
    for direction in [Direction::Asc, Direction::Desc] {
        let by_identifier = SortPlan::compile(
            vec![SortTerm {
                field: Field::Id,
                direction,
            }],
            &schema,
        )
        .unwrap();
        for op in [Operator::Lt, Operator::Lte, Operator::Gt, Operator::Gte] {
            let filter = CompiledFilter::compile(
                predicate("N", op, Operand::One(real("9007199254740993"))),
                &schema,
            )
            .unwrap();
            let mut expected = documents
                .iter()
                .filter(|doc| filter.matches(&doc.record).unwrap())
                .map(|doc| &doc.record)
                .collect::<Vec<_>>();
            expected.sort_by(|a, b| by_identifier.compare(a, b).unwrap());
            let mut after = None;
            for record in expected.into_iter().map(Some).chain([None]) {
                let mut page = store
                    .search_candidates(
                        &stamp,
                        CandidateQuery {
                            kinds: &kinds,
                            filter: Some(&filter),
                            sort: &by_identifier,
                            query: None,
                            after: after.as_ref(),
                            limit: 1,
                        },
                    )
                    .await
                    .unwrap();
                assert_eq!(page.len(), usize::from(record.is_some()));
                after = page.pop();
                assert_eq!(after.as_ref().map(|c| &c.id), record.map(|r| &r.id));
            }
        }
    }
    for expression in [
        predicate("N", Operator::Gt, Operand::One(real("9007199254740992"))),
        predicate("N", Operator::Lt, Operand::One(real("1e1000000"))),
        Expression::Not(Box::new(predicate(
            "N",
            Operator::Eq,
            Operand::One(real("0")),
        ))),
        predicate(
            "T",
            Operator::Contains,
            Operand::One(Value::Scalar(Scalar::Text("測定\0".into()))),
        ),
        predicate(
            "J",
            Operator::Eq,
            Operand::One(Value::Scalar(Scalar::Json(
                serde_json::from_str(r#"{"s":"\u0000","n":1,"large":9007199254740993}"#).unwrap(),
            ))),
        ),
        predicate(
            "A",
            Operator::Eq,
            Operand::One(Value::Array {
                element_kind: Kind::Integer,
                values: vec![
                    Scalar::Integer(Number::integer("1").unwrap()),
                    Scalar::Integer(Number::integer("2").unwrap()),
                    Scalar::Integer(Number::integer("2").unwrap()),
                ],
            }),
        ),
    ] {
        let filter = CompiledFilter::compile(expression, &schema).unwrap();
        assert_eq!(
            store
                .search_candidates(
                    &by_id,
                    CandidateQuery {
                        kinds: &kinds,
                        filter: Some(&filter),
                        sort: &sort,
                        query: None,
                        after: None,
                        limit: 64,
                    }
                )
                .await,
            Err(SearchError::Invalid)
        );
        let rows = store
            .search_candidates(
                &stamp,
                CandidateQuery {
                    kinds: &kinds,
                    filter: Some(&filter),
                    sort: &sort,
                    query: None,
                    after: None,
                    limit: 64,
                },
            )
            .await
            .unwrap();
        let actual = rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        let mut expected = documents
            .iter()
            .filter(|d| filter.matches(&d.record).unwrap())
            .map(|d| d.record.id.clone())
            .collect::<Vec<_>>();
        expected.sort();
        assert_eq!(actual, expected);
    }
    // Both polarities must retain candidates: a private reference can disappear
    // from the canonical representation, changing the result of NOT or is_set.
    for invert in [false, true] {
        let p = predicate(
            "R",
            Operator::Eq,
            Operand::One(Value::Scalar(Scalar::Object("private-target".into()))),
        );
        let filter = CompiledFilter::compile(
            if invert {
                Expression::Not(Box::new(p))
            } else {
                p
            },
            &schema,
        )
        .unwrap();
        assert_eq!(
            store
                .search_candidates(
                    &stamp,
                    CandidateQuery {
                        kinds: &kinds,
                        filter: Some(&filter),
                        sort: &sort,
                        query: None,
                        after: None,
                        limit: 64
                    }
                )
                .await
                .unwrap()
                .len(),
            documents.len()
        );
    }
    event(&owner, "synthetic-pending-0001").await;
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Ready(stamp.clone())
    );
    assert!(store.search_pending(&lease, 256).await.unwrap().is_empty());
    let mut tx = owner.begin().await.unwrap();
    sqlx::query(COMPLETE)
        .bind("synthetic-pending-0001")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert!(store.search_pending(&lease, 256).await.unwrap().is_empty());
    store.search_recheck(&by_id).await.unwrap();
    sqlx::query(COMPLETE)
        .bind("synthetic-pending-0001")
        .execute(&owner)
        .await
        .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    assert_eq!(store.search_recheck(&stamp).await, Err(SearchError::Stale));
    // Older untagged publications can affect any predicate or sort.
    assert_eq!(store.search_recheck(&by_id).await, Err(SearchError::Stale));
    sqlx::query("UPDATE openmis_control.operation SET revision=revision+1 WHERE id='synthetic-pending-0001'").execute(&owner).await.unwrap();
    assert_eq!(store.search_pending(&lease, 256).await.unwrap().len(), 1);
    // A lower-sorting event committed later must survive acknowledgment of the
    // previously observed batch. No sequence/high-water mark is trusted.
    event(&owner, "aaaaaaaa-later-event").await;
    sqlx::query(COMPLETE)
        .bind("aaaaaaaa-later-event")
        .execute(&owner)
        .await
        .unwrap();
    store
        .search_apply(
            &mut lease,
            Batch {
                upserts: &[],
                deletes: &[],
                acknowledged: &["synthetic-pending-0001".into()],
                checkpoint: None,
                scan_complete: true,
                schema: &schema,
            },
            60,
        )
        .await
        .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    assert_eq!(
        store.search_pending(&lease, 256).await.unwrap()[0].operation,
        "aaaaaaaa-later-event"
    );
    store
        .search_apply(
            &mut lease,
            Batch {
                upserts: &[],
                deletes: &[("objects".into(), "a".into())],
                acknowledged: &["aaaaaaaa-later-event".into()],
                checkpoint: None,
                scan_complete: true,
                schema: &schema,
            },
            60,
        )
        .await
        .unwrap();
    let Readiness::Ready(current) = store.search_readiness().await.unwrap() else {
        panic!("drained")
    };
    assert_eq!(current.publication_revision, stamp.publication_revision + 2);
    assert_eq!(
        store
            .search_anchor(&current, &sort, "objects", "a", "revision:a")
            .await,
        Err(SearchError::Stale)
    );
    let retired = lease.generation().to_owned();
    // Control-only simulated owner change; no native applications are running.
    sqlx::query(
        "UPDATE openmis_control.installation SET epoch=2,active_family='openbis',mode='read_only'",
    )
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Unavailable
    );
    assert!(store.search_pending(&lease, 256).await.is_err());
    sqlx::query(
        "UPDATE openmis_control.installation SET epoch=3,active_family='openmis',mode='enabled'",
    )
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    let mut new = store.search_claim(60).await.unwrap();
    assert_ne!(new.generation(), retired);
    assert_eq!(store.search_release(lease).await, Err(SearchError::Stale));
    assert_eq!(
        store.search_collect_retired(256).await.unwrap(),
        (documents.len() - 1) as u64
    );
    store
        .search_apply(
            &mut new,
            Batch {
                upserts: &[],
                deletes: &[],
                acknowledged: &[],
                checkpoint: None,
                scan_complete: true,
                schema: &schema,
            },
            60,
        )
        .await
        .unwrap();
    sqlx::query("INSERT INTO openmis_control.handover(id,installation_id,source_family,target_family,old_epoch,new_epoch,compatibility_report_id,state,completed_at) VALUES('fixture-return','search-fixture','openbis','openmis',2,3,'fixture-report','openmis_active',clock_timestamp())").execute(&owner).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.derived_search_generation(installation_id,revision,handover_id) VALUES('search-fixture',1,'fixture-return')").execute(&owner).await.unwrap();
    assert_eq!(
        store.search_readiness().await.unwrap(),
        Readiness::Rebuilding
    );
    assert_eq!(
        store.search_pending(&new, 256).await.unwrap_err(),
        SearchError::Stale
    );
    let replacement = store.search_claim(60).await.unwrap();
    assert_ne!(replacement.generation(), new.generation());
    sqlx::query("UPDATE openmis_control.search_projection_state SET lease_until=clock_timestamp()-interval '1 second'").execute(&owner).await.unwrap();
    assert_eq!(
        store.search_pending(&replacement, 256).await.unwrap_err(),
        SearchError::Stale
    );
    let reclaimed = store.search_claim(60).await.unwrap();
    assert_eq!(reclaimed.generation(), replacement.generation());
    assert_eq!(
        store.search_release(replacement).await,
        Err(SearchError::Stale)
    );
    store.search_release(reclaimed).await.unwrap();
    store.close().await;
    owner.close().await;
}
