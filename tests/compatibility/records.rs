use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{
        Browse, CanonicalRecord, ReadBarrier, ReadError, ReadSettings, RecordKind, RecordReader,
    },
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    future::{Future, ready},
    str::FromStr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
struct Gate {
    entries: AtomicUsize,
    finishes: AtomicUsize,
    reject_before: AtomicBool,
    reject_after: AtomicBool,
    resources: Mutex<Vec<String>>,
}
struct TestBarrier(Arc<Gate>);
impl ReadBarrier for TestBarrier {
    type Permit = String;
    fn enter(
        &self,
        resources: Vec<String>,
    ) -> impl Future<Output = Result<String, ReadError>> + Send {
        self.0.entries.fetch_add(1, Ordering::SeqCst);
        *self.0.resources.lock().unwrap() = resources;
        ready(if self.0.reject_before.load(Ordering::SeqCst) {
            Err(ReadError::Unavailable)
        } else {
            Ok("fixture-publication-revision".into())
        })
    }
    fn revision<'a>(&self, permit: &'a String) -> &'a str {
        permit
    }
    fn cursor_revision<'a>(&self, permit: &'a String) -> &'a str {
        permit
    }
    fn record_revision(&self, permit: &String, _resources: &[String]) -> Result<String, ReadError> {
        Ok(permit.clone())
    }
    fn finish(&self, _: String) -> impl Future<Output = Result<(), ReadError>> + Send {
        self.0.finishes.fetch_add(1, Ordering::SeqCst);
        ready(if self.0.reject_after.load(Ordering::SeqCst) {
            Err(ReadError::Unavailable)
        } else {
            Ok(())
        })
    }
}
async fn setup() -> (PgPool, RecordReader<TestBarrier>, Arc<Gate>, String, String) {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            PgConnectOptions::from_str(
                &std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                    .expect("Explicit native fixture required"),
            )
            .unwrap()
            .disable_statement_logging(),
        )
        .await
        .unwrap();
    let access = AccessDirectory::new(pool.clone(), true);
    let admin = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let observer = access
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let gate = Arc::new(Gate::default());
    let reader = RecordReader::new(
        pool.clone(),
        access,
        TestBarrier(gate.clone()),
        ReadSettings {
            max_page_size: 256,
            max_scan: 1024,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    (pool, reader, gate, admin, observer)
}
#[tokio::test]
async fn canonical_detail_preserves_values_and_requires_both_publication_checks() {
    let (pool, reader, gate, admin, _) = setup().await;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let record = reader
        .detail(&admin, 0, RecordKind::Objects, &id)
        .await
        .unwrap();
    let CanonicalRecord::Object(object) = &record else {
        panic!("Object kind required")
    };
    assert_eq!(
        object.entity.properties["OM_FIXTURE_INTEGER"].values,
        vec![openmis_domain::entities::values::ScalarValue::Integer(
            "9007199254740993".into()
        )]
    );
    assert_eq!(gate.entries.load(Ordering::SeqCst), 1);
    assert_eq!(gate.finishes.load(Ordering::SeqCst), 1);
    assert!(!gate.resources.lock().unwrap().is_empty());
    gate.reject_after.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .detail(&admin, 0, RecordKind::Objects, &id)
            .await
            .unwrap_err(),
        ReadError::Unavailable
    );
    gate.reject_after.store(false, Ordering::SeqCst);
    gate.reject_before.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .detail(&admin, 0, RecordKind::Objects, &id)
            .await
            .unwrap_err(),
        ReadError::Unavailable
    );
    pool.close().await;
}
#[tokio::test]
async fn denied_and_missing_records_share_a_negative_publication_boundary() {
    let (pool, reader, gate, _, observer) = setup().await;
    let visible = reader
        .list(&observer, 0, RecordKind::Spaces, Browse::first(256))
        .await
        .unwrap();
    let all: Vec<String> = sqlx::query_scalar("SELECT code FROM spaces ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    let hidden = all
        .iter()
        .find(|id| !visible.items.iter().any(|r| r.id() == *id))
        .expect("Fixture includes a hidden space");
    let before = gate.entries.load(Ordering::SeqCst);
    for id in [hidden.as_str(), "missing-space"] {
        assert_eq!(
            reader
                .detail(&observer, 0, RecordKind::Spaces, id)
                .await
                .unwrap_err(),
            ReadError::NotFound
        );
        assert_eq!(
            reader
                .check_visibility(&observer, 0, RecordKind::Spaces, id)
                .await,
            Err(ReadError::NotFound)
        );
    }
    assert_eq!(gate.entries.load(Ordering::SeqCst), before + 4);
    assert_eq!(
        *gate.resources.lock().unwrap(),
        vec!["native:access".to_owned(), "records:spaces".to_owned()]
    );
    gate.reject_before.store(true, Ordering::SeqCst);
    for id in [hidden.as_str(), "missing-space"] {
        assert_eq!(
            reader
                .detail(&observer, 0, RecordKind::Spaces, id)
                .await
                .unwrap_err(),
            ReadError::Unavailable
        );
        assert_eq!(
            reader
                .check_visibility(&observer, 0, RecordKind::Spaces, id)
                .await,
            Err(ReadError::Unavailable)
        );
    }
    let before = gate.entries.load(Ordering::SeqCst);
    assert_eq!(
        reader
            .detail("999999999", 0, RecordKind::Spaces, "missing-space")
            .await
            .unwrap_err(),
        ReadError::NotFound
    );
    assert_eq!(
        gate.entries.load(Ordering::SeqCst),
        before,
        "Unknown principals must be denied before publication admission"
    );
    pool.close().await;
}
#[tokio::test]
async fn queued_status_checks_the_same_visibility_without_loading_record_contents() {
    let (pool, reader, gate, admin, _) = setup().await;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let kind = RecordKind::Objects;
    reader.detail(&admin, 0, kind, &id).await.unwrap();
    let expected = gate.resources.lock().unwrap().clone();
    let small = RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        TestBarrier(gate.clone()),
        ReadSettings {
            max_page_size: 1,
            max_scan: 1024,
            max_native_bytes: 1024,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    assert_eq!(
        small.detail(&admin, 0, kind, &id).await.unwrap_err(),
        ReadError::Capacity
    );
    gate.resources.lock().unwrap().clear();
    small.check_visibility(&admin, 0, kind, &id).await.unwrap();
    assert_eq!(*gate.resources.lock().unwrap(), expected);
    assert_eq!(gate.finishes.load(Ordering::SeqCst), 2);
    gate.reject_after.store(true, Ordering::SeqCst);
    assert_eq!(
        small.check_visibility(&admin, 0, kind, &id).await,
        Err(ReadError::Unavailable)
    );
    gate.reject_after.store(false, Ordering::SeqCst);
    gate.reject_before.store(true, Ordering::SeqCst);
    assert_eq!(
        small.check_visibility(&admin, 0, kind, &id).await,
        Err(ReadError::Unavailable)
    );
    pool.close().await;
}

#[tokio::test]
async fn canonical_browse_is_bounded_stable_and_only_returns_visible_records() {
    let (pool, reader, gate, admin, observer) = setup().await;
    for kind in [
        RecordKind::Spaces,
        RecordKind::Projects,
        RecordKind::Collections,
        RecordKind::Objects,
        RecordKind::Datasets,
    ] {
        let all = reader
            .list(&admin, 0, kind, Browse::first(256))
            .await
            .unwrap();
        assert!(!all.items.is_empty());
        if all.items.len() > 1 {
            reader
                .list(&admin, 0, kind, Browse::first(1))
                .await
                .unwrap();
            assert!(
                gate.resources.lock().unwrap().contains(
                    &openmis_compatibility::openbis_7_0::records::record_resource(
                        kind,
                        all.items[1].id()
                    )
                ),
                "The visible lookahead record also needs a publication permit"
            );
        }
        let mut query = Browse::first(1);
        let mut ids = Vec::new();
        loop {
            let page = reader.list(&admin, 0, kind, query.clone()).await.unwrap();
            assert!(page.items.len() <= 1);
            ids.extend(page.items.iter().map(|r| r.id().to_owned()));
            match page.next {
                Some(after) => query.after = Some(after),
                None => break,
            }
        }
        assert_eq!(
            ids,
            all.items
                .iter()
                .map(|r| r.id().to_owned())
                .collect::<Vec<_>>()
        );
        let visible = reader
            .list(&observer, 0, kind, Browse::first(256))
            .await
            .unwrap();
        for item in visible.items {
            reader.detail(&observer, 0, kind, item.id()).await.unwrap();
        }
    }
    assert_eq!(
        reader
            .list(&admin, 0, RecordKind::Objects, Browse::first(0))
            .await
            .unwrap_err(),
        ReadError::Invalid
    );
    assert_eq!(
        reader
            .list(&admin, 0, RecordKind::Objects, Browse::first(257))
            .await
            .unwrap_err(),
        ReadError::Invalid
    );
    pool.close().await;
}

#[tokio::test]
async fn record_and_definition_transfer_budgets_are_enforced_before_returning_data() {
    let (pool, _, gate, admin, _) = setup().await;
    let reader = RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        TestBarrier(gate.clone()),
        ReadSettings {
            max_page_size: 1,
            max_scan: 1024,
            max_native_bytes: 1024,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        reader
            .detail(&admin, 0, RecordKind::Objects, &id)
            .await
            .unwrap_err(),
        ReadError::Capacity
    );
    assert_eq!(gate.finishes.load(Ordering::SeqCst), 0);
    let before = gate.entries.load(Ordering::SeqCst);
    assert_eq!(
        reader
            .detail(&admin, 0, RecordKind::Objects, &"x".repeat(1025))
            .await
            .unwrap_err(),
        ReadError::Invalid
    );
    assert_eq!(gate.entries.load(Ordering::SeqCst), before);
    pool.close().await;
}
