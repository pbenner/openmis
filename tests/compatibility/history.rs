#[path = "../support/native_read_gate.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    history::{HistoryBrowse, HistoryReader},
    records::{ReadError, ReadSettings, RecordKind},
};
use openmis_domain::entities::history::{HistoryChange, HistoryValue};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use support::{Barrier, Gate};

async fn setup() -> (PgPool, HistoryReader<Barrier>, Arc<Gate>, String, String) {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                .expect("Explicit native fixture required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let gate = Arc::new(Gate::default());
    let reader = HistoryReader::new(
        pool.clone(),
        access,
        Barrier(gate.clone()),
        ReadSettings {
            max_page_size: 256,
            max_scan: 4096,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    (pool, reader, gate, actor, id)
}
#[tokio::test]
async fn history_preserves_native_intervals_exact_values_and_stable_identities() {
    let (pool, reader, _, actor, id) = setup().await;
    let page = reader
        .list(
            &actor,
            0,
            RecordKind::Objects,
            &id,
            HistoryBrowse::first(256),
        )
        .await
        .unwrap();
    assert!(page.next.is_none());
    assert!(!page.items.is_empty());
    let historic=page.items.iter().find(|e| matches!(&e.change,HistoryChange::Property{code,value:HistoryValue::Text(v),..} if code=="OM_FIXTURE_VARCHAR" && v=="Unicode ü and spaces")).unwrap();
    assert!(historic.valid_until_unix_micros.is_some());
    assert!(historic.actor_id.is_some());
    assert_eq!(historic.provenance.table, "sample_properties_history");
    assert!(page.items.iter().any(|e| matches!(&e.change,HistoryChange::Property{code,value:HistoryValue::Text(v),..} if code=="OM_FIXTURE_INTEGER" && v=="9007199254740993")));
    assert!(page.items.iter().any(|e| matches!(&e.change,HistoryChange::Property{value:HistoryValue::Json(v),..} if v.contains("9007199254740993"))));
    assert!(
        page.items
            .iter()
            .any(|e| matches!(&e.change, HistoryChange::Relationship { .. }))
    );
    let ids: std::collections::BTreeSet<_> = page.items.iter().map(|e| &e.id).collect();
    assert_eq!(ids.len(), page.items.len());
    let access = AccessDirectory::new(pool.clone(), true);
    let observer = access
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let context = access.current(&observer).await.unwrap().unwrap();
    let spaces: Vec<(i64, String)> = sqlx::query_as("SELECT id,code FROM spaces ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    let hidden = spaces
        .into_iter()
        .find(|(key, _)| {
            openmis_domain::authorization::authorize(
                &context,
                openmis_domain::authorization::Action::Read,
                &openmis_domain::authorization::Resource {
                    space_id: Some(key.to_string()),
                    project_id: None,
                    is_internal: false,
                },
                0,
            )
            .is_err()
        })
        .unwrap()
        .1;
    assert_eq!(
        reader
            .list(
                &observer,
                0,
                RecordKind::Spaces,
                &hidden,
                HistoryBrowse::first(256)
            )
            .await
            .unwrap_err(),
        ReadError::NotFound
    );
}
#[tokio::test]
async fn history_pages_are_bound_to_root_actor_and_publication_revision() {
    let (_, reader, gate, actor, id) = setup().await;
    let full = reader
        .list(
            &actor,
            0,
            RecordKind::Objects,
            &id,
            HistoryBrowse::first(256),
        )
        .await
        .unwrap();
    let mut page = reader
        .list(&actor, 0, RecordKind::Objects, &id, HistoryBrowse::first(3))
        .await
        .unwrap();
    let cursor = page.next.clone().unwrap();
    let mut collected = page.items;
    while let Some(next) = page.next {
        page = reader
            .list(
                &actor,
                0,
                RecordKind::Objects,
                &id,
                HistoryBrowse {
                    limit: 3,
                    after: Some(next),
                },
            )
            .await
            .unwrap();
        collected.extend(page.items);
    }
    assert_eq!(collected, full.items);
    gate.generation.fetch_add(1, Ordering::SeqCst);
    assert_eq!(
        reader
            .list(
                &actor,
                0,
                RecordKind::Objects,
                &id,
                HistoryBrowse {
                    limit: 3,
                    after: Some(cursor)
                }
            )
            .await
            .unwrap_err(),
        ReadError::StaleCursor
    );
    gate.reject_before.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .list(&actor, 0, RecordKind::Objects, &id, HistoryBrowse::first(3))
            .await
            .unwrap_err(),
        ReadError::Unavailable
    );
    gate.reject_before.store(false, Ordering::SeqCst);
    gate.reject_after.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .list(&actor, 0, RecordKind::Objects, &id, HistoryBrowse::first(3))
            .await
            .unwrap_err(),
        ReadError::Unavailable
    );
}

#[tokio::test]
async fn native_property_history_matches_the_independent_api_observations() {
    let (_, reader, _, actor, id) = setup().await;
    let page = reader
        .list(
            &actor,
            0,
            RecordKind::Objects,
            &id,
            HistoryBrowse::first(256),
        )
        .await
        .unwrap();
    let observed: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::env::var("OPENMIS_NATIVE_OBSERVATIONS").expect("Native oracle evidence required"),
        )
        .unwrap(),
    )
    .unwrap();
    let expected = observed["cases"]["history"]["record_after_update"]["history"]
        .as_array()
        .unwrap();
    let expected: std::collections::BTreeSet<_> = expected
        .iter()
        .filter(|e| e["@type"] == "as.dto.history.PropertyHistoryEntry")
        .map(|e| {
            (
                e["propertyName"].as_str().unwrap().to_owned(),
                e["propertyValue"].as_str().unwrap().to_owned(),
                e["validFrom"].as_i64().unwrap(),
                e["validTo"].as_i64(),
            )
        })
        .collect();
    let actual: std::collections::BTreeSet<_> = page
        .items
        .iter()
        .filter_map(|e| {
            let HistoryChange::Property {
                code,
                datatype,
                value,
            } = &e.change
            else {
                return None;
            };
            let value = match value {
                HistoryValue::Text(v)
                | HistoryValue::Json(v)
                | HistoryValue::Object(v)
                | HistoryValue::VocabularyLabel(v) => v.clone(),
                HistoryValue::Array(values) => {
                    let values: Vec<serde_json::Value> = values
                        .iter()
                        .map(|v| match v {
                            None => serde_json::Value::Null,
                            Some(v) if datatype == "ARRAY_STRING" => {
                                serde_json::Value::String(v.clone())
                            }
                            Some(v) if datatype == "ARRAY_TIMESTAMP" => serde_json::Value::String(
                                chrono::DateTime::parse_from_rfc3339(v)
                                    .unwrap()
                                    .format("%Y-%m-%d %H:%M:%S %z")
                                    .to_string(),
                            ),
                            Some(v) => serde_json::from_str(v).unwrap(),
                        })
                        .collect();
                    serde_json::to_string(&values).unwrap()
                }
                other => panic!("Unexpected seeded native value: {other:?}"),
            };
            Some((
                code.clone(),
                value,
                e.valid_from_unix_micros / 1000,
                e.valid_until_unix_micros.map(|t| t / 1000),
            ))
        })
        .collect();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn history_uses_each_native_owner_mapping_and_enforces_transfer_budgets() {
    let (pool, reader, _, actor, id) = setup().await;
    for (kind, sql) in [
        (RecordKind::Spaces, "SELECT code FROM spaces ORDER BY id"),
        (
            RecordKind::Projects,
            "SELECT perm_id FROM projects ORDER BY id",
        ),
        (
            RecordKind::Collections,
            "SELECT perm_id FROM experiments_all ORDER BY id",
        ),
        (
            RecordKind::Datasets,
            "SELECT data_all.code FROM data_all JOIN data_set_types t ON t.id=dsty_id WHERE NOT t.is_managed_internally ORDER BY data_all.id",
        ),
    ] {
        let ids: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(!ids.is_empty());
        for id in ids {
            let page = reader
                .list(&actor, 0, kind, &id, HistoryBrowse::first(256))
                .await
                .unwrap();
            assert!(
                page.items
                    .iter()
                    .all(|e| e.entity_id == id && e.entity_kind == kind.name())
            );
        }
    }
    let small = HistoryReader::new(
        pool.clone(),
        AccessDirectory::new(pool, true),
        Barrier(Arc::new(Gate::default())),
        ReadSettings {
            max_page_size: 1,
            max_scan: 1,
            max_native_bytes: 1024,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    assert_eq!(
        small
            .list(&actor, 0, RecordKind::Objects, &id, HistoryBrowse::first(1))
            .await
            .unwrap_err(),
        ReadError::Capacity
    );
}

#[tokio::test]
async fn history_revisions_are_timezone_independent_and_negative_reads_are_guarded() {
    let (pool, reader, gate, actor, id) = setup().await;
    let expected = reader
        .list(
            &actor,
            0,
            RecordKind::Objects,
            &id,
            HistoryBrowse::first(256),
        )
        .await
        .unwrap();
    let zoned = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET TIME ZONE 'Pacific/Honolulu'")
                    .execute(c)
                    .await?;
                Ok(())
            })
        })
        .connect_with(
            std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                .unwrap()
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let settings = ReadSettings {
        max_page_size: 256,
        max_scan: 4096,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    };
    let other = HistoryReader::new(
        zoned.clone(),
        AccessDirectory::new(zoned, true),
        Barrier(Arc::new(Gate::default())),
        settings,
    )
    .unwrap();
    let actual = other
        .list(
            &actor,
            0,
            RecordKind::Objects,
            &id,
            HistoryBrowse::first(256),
        )
        .await
        .unwrap();
    assert_eq!(actual.items, expected.items);
    assert_eq!(actual.revision, expected.revision);
    let small = HistoryReader::new(
        pool.clone(),
        AccessDirectory::new(pool, true),
        Barrier(Arc::new(Gate::default())),
        ReadSettings {
            max_native_bytes: 1024,
            ..settings
        },
    )
    .unwrap();
    assert_eq!(
        small
            .list(
                &actor,
                0,
                RecordKind::Objects,
                &id,
                HistoryBrowse::first(256)
            )
            .await
            .unwrap_err(),
        ReadError::Capacity
    );
    gate.reject_before.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .list(
                &actor,
                0,
                RecordKind::Objects,
                "missing-history-root",
                HistoryBrowse::first(256)
            )
            .await
            .unwrap_err(),
        ReadError::Unavailable
    );
    let admitted = gate.entries.load(Ordering::SeqCst);
    assert_eq!(
        reader
            .list(
                "999999999",
                0,
                RecordKind::Objects,
                &id,
                HistoryBrowse::first(256)
            )
            .await
            .unwrap_err(),
        ReadError::NotFound
    );
    assert_eq!(gate.entries.load(Ordering::SeqCst), admitted);
}
