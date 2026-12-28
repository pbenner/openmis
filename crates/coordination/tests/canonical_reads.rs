use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{
        ACCESS_RESOURCE, Browse, DEFINITION_RESOURCE, ReadBarrier, ReadError, ReadSettings,
        RecordKind, RecordReader, query_resource, record_resource,
    },
};
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    publication::{Publication, ReadLimits},
};
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

async fn connect(url: &str) -> PgConnection {
    PgConnection::connect_with(
        &url.parse::<PgConnectOptions>()
            .unwrap()
            .disable_statement_logging(),
    )
    .await
    .unwrap()
}
fn endpoint(prefix: &str, database: &str) -> (DatabaseConfig, String) {
    let mut url =
        url::Url::parse(&std::env::var(format!("OPENMIS_{prefix}_URL")).unwrap()).unwrap();
    url.set_path(database);
    let config = DatabaseConfig::new(
        url.to_string(),
        database.into(),
        std::env::var(format!("OPENMIS_{prefix}_ROLE")).unwrap(),
        2,
    )
    .unwrap();
    (config, url.to_string())
}
#[tokio::test]
async fn real_record_permits_reject_version_changes_and_keep_page_cursors_stable() {
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let database = format!("canonical_read_{id}");
    let mut administrator = connect(
        &std::env::var("OPENMIS_PARTICIPANT_A_ADMIN_URL")
            .expect("Explicit isolated control administrator required"),
    )
    .await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE {database} OWNER fixture_migrator"
    )))
    .execute(&mut administrator)
    .await
    .unwrap();
    let (migration, migration_url) = endpoint("CONTROL_MIGRATION_TEST", &database);
    let (runtime, _) = endpoint("CONTROL_RUNTIME_TEST", &database);
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            &database,
            serde_json::json!({"release":"7.0.0","control_only_test":true}),
        )
        .await
        .unwrap();
    let limits = ReadLimits {
        max_resources: 1024,
        max_response_bytes: 8_388_608,
        max_active_reads: 2,
        max_wait: Duration::ZERO,
        poll_interval: Duration::from_millis(10),
        deadline: Duration::from_secs(5),
    };
    let gate = Publication::new(store.clone(), limits).unwrap();
    let base = vec![
        ACCESS_RESOURCE.into(),
        DEFINITION_RESOURCE.into(),
        query_resource(RecordKind::Objects),
    ];
    assert!(matches!(
        gate.enter(base.clone()).await,
        Err(ReadError::Unavailable)
    ));
    let mut admin = connect(&migration_url).await;
    sqlx::query("UPDATE openmis_control.installation SET mode='enabled',active_family='openmis',epoch=1 WHERE singleton").execute(&mut admin).await.unwrap();
    let mut first = base.clone();
    first.push(record_resource(RecordKind::Objects, "one"));
    let mut second = base.clone();
    second.push(record_resource(RecordKind::Objects, "two"));
    let p1 = gate.enter(first.clone()).await.unwrap();
    let p2 = gate.enter(second).await.unwrap();
    assert_ne!(gate.revision(&p1), gate.revision(&p2));
    assert_eq!(gate.cursor_revision(&p1), gate.cursor_revision(&p2));
    assert!(matches!(
        gate.enter(base.clone()).await,
        Err(ReadError::Capacity)
    ));
    gate.finish(p2).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
        .bind(record_resource(RecordKind::Objects,"one")).execute(&mut admin).await.unwrap();
    assert!(matches!(gate.finish(p1).await, Err(ReadError::Unavailable)));
    let fresh = gate.enter(first).await.unwrap();
    let old_cursor = gate.cursor_revision(&fresh).to_owned();
    gate.finish(fresh).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
        .bind(query_resource(RecordKind::Objects)).execute(&mut admin).await.unwrap();
    let changed = gate.enter(base).await.unwrap();
    assert_ne!(gate.cursor_revision(&changed), old_cursor);
    sqlx::query("UPDATE openmis_control.installation SET epoch=epoch+1 WHERE singleton")
        .execute(&mut admin)
        .await
        .unwrap();
    assert!(matches!(
        gate.finish(changed).await,
        Err(ReadError::Unavailable)
    ));
    let legacy_options = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .unwrap()
        .parse::<PgConnectOptions>()
        .unwrap()
        .disable_statement_logging();
    let legacy = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect_with(legacy_options)
        .await
        .unwrap();
    let directory = AccessDirectory::new(legacy.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let reader = RecordReader::new(
        legacy.clone(),
        directory,
        gate.clone(),
        ReadSettings {
            max_page_size: 256,
            max_scan: 1024,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let first = reader
        .list(&actor, 0, RecordKind::Objects, Browse::first(1))
        .await
        .unwrap();
    let detail = reader
        .detail(&actor, 0, RecordKind::Objects, first.items[0].id())
        .await
        .unwrap();
    assert_eq!(
        first.items[0].revision(),
        detail.revision(),
        "An entity revision must be identical in a list and its detail view"
    );
    let mut next = Browse::first(1);
    next.after = Some(first.next.unwrap());
    let second = reader
        .list(&actor, 0, RecordKind::Objects, next.clone())
        .await
        .unwrap();
    assert_ne!(first.items[0].id(), second.items[0].id());
    sqlx::query(
        "UPDATE openmis_control.publication_version SET version=version+1 WHERE resource=$1",
    )
    .bind(query_resource(RecordKind::Objects))
    .execute(&mut admin)
    .await
    .unwrap();
    assert!(matches!(
        reader.list(&actor, 0, RecordKind::Objects, next).await,
        Err(ReadError::StaleCursor)
    ));
    let unchanged = reader
        .detail(&actor, 0, RecordKind::Objects, first.items[0].id())
        .await
        .unwrap();
    assert_eq!(
        unchanged.revision(),
        first.items[0].revision(),
        "A query-only version change must not change an unchanged entity revision"
    );
    legacy.close().await;
    admin.close().await.unwrap();
    store.close().await;
    administrator.close().await.unwrap();
}
