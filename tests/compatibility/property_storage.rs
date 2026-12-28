//! This suite requires a separate restored native database, never the running
//! Java baseline. Every property change rolls back; sequences may advance.
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{ValidationRequest, normalize_value, validate_in},
    mutations::{
        MutationError,
        property_storage::{PropertyPlan, PropertyRequest},
    },
    research::object_in,
};
use openmis_domain::{entities::values::Properties, metadata::definitions::EntityKind};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeSet, str::FromStr};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn pool() -> PgPool {
    let url =
        std::env::var("OPENMIS_NATIVE_MAIN_URL").expect("Explicit restored native copy required");
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
async fn rows(c: &mut PgConnection, owner: i64) -> Vec<Value> {
    sqlx::query_scalar("SELECT to_jsonb(p) FROM sample_properties p WHERE samp_id=$1 ORDER BY id")
        .bind(owner)
        .fetch_all(c)
        .await
        .unwrap()
}
async fn plan(
    c: &mut PgConnection,
    directory: &AccessDirectory,
    actor: &str,
    id: &str,
    values: &Properties,
    supplied: &BTreeSet<String>,
) -> PropertyPlan {
    let current = object_in(c, id).await.unwrap().unwrap();
    let validated = validate_in(
        c,
        directory,
        ValidationRequest {
            supplied: None,
            actor,
            now: 0,
            kind: EntityKind::Object,
            type_code: &current.entity.type_code,
            values,
            previous: Some((current.technical_id, &current.entity.properties)),
        },
    )
    .await
    .unwrap();
    PropertyPlan::prepare_in(
        c,
        PropertyRequest {
            kind: EntityKind::Object,
            type_code: &current.entity.type_code,
            owner: current.technical_id,
            actor: actor.parse().unwrap(),
            validated: &validated,
            supplied,
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn native_property_storage_preserves_values_identity_attribution_and_transaction_binding() {
    let _serial = SERIAL.lock().await;
    let pool = pool().await;
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let mut tx = pool.begin().await.unwrap();
    let id: String =
        sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1' FOR UPDATE NOWAIT")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let original = object_in(&mut tx, &id).await.unwrap().unwrap();
    let owner = original.technical_id;
    let original_rows = rows(&mut tx, owner).await;
    let mut values = original.entity.properties.clone();
    let all: BTreeSet<_> = values.keys().cloned().collect();
    let mut unchanged = plan(&mut tx, &directory, &actor, &id, &values, &all).await;
    assert!(unchanged.allocated_ids().is_empty());
    let mut foreign = pool.begin().await.unwrap();
    assert!(matches!(
        unchanged.apply_in(&mut foreign).await,
        Err(MutationError::Changed)
    ));
    foreign.rollback().await.unwrap();
    unchanged.apply_in(&mut tx).await.unwrap();
    assert_eq!(
        rows(&mut tx, owner).await,
        original_rows,
        "Writing unchanged values must preserve native row attribution and timestamps"
    );
    assert!(matches!(
        unchanged.apply_in(&mut tx).await,
        Err(MutationError::Changed)
    ));

    let mut supplied = BTreeSet::new();
    for (datatype, input) in [
        ("VARCHAR", "changed by another actor ü"),
        ("JSON", r#"{"large":9007199254740993,"nested":[null,true]}"#),
        ("ARRAY_INTEGER", "[9007199254740993,null,-2]"),
        ("ARRAY_REAL", r#"[1.25,null,"NaN","-Infinity"]"#),
        ("ARRAY_STRING", r#"["",null,"ü"]"#),
        ("ARRAY_TIMESTAMP", r#"["2026-02-01 12:00:00 +0000",null]"#),
    ] {
        let code = format!("OM_FIXTURE_{datatype}");
        supplied.insert(code.clone());
        values.insert(code, normalize_value(datatype, input).unwrap());
    }
    let mut update = plan(&mut tx, &directory, &actor, &id, &values, &supplied).await;
    assert!(update.allocated_ids().is_empty());
    update.apply_in(&mut tx).await.unwrap();
    let changed_rows = rows(&mut tx, owner).await;
    assert_eq!(changed_rows.len(), original_rows.len());
    for (old, new) in original_rows.iter().zip(&changed_rows) {
        for field in [
            "id",
            "pers_id_author",
            "pers_id_registerer",
            "registration_timestamp",
        ] {
            assert_eq!(
                old[field], new[field],
                "Existing row {field} must be preserved"
            );
        }
    }
    let roundtrip = object_in(&mut tx, &id).await.unwrap().unwrap();
    for code in &supplied {
        // Timestamp values use RFC3339 in canonical reads and the native UTC
        // representation in normalized writes; normalize before comparison.
        let validated = validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                supplied: None,
                actor: &actor,
                now: 0,
                kind: EntityKind::Object,
                type_code: &original.entity.type_code,
                values: &roundtrip.entity.properties,
                previous: Some((owner, &roundtrip.entity.properties)),
            },
        )
        .await
        .unwrap();
        assert_eq!(validated.values()[code], values[code], "{code}");
    }
    let mut equal = plan(&mut tx, &directory, &actor, &id, &values, &supplied).await;
    equal.apply_in(&mut tx).await.unwrap();
    assert_eq!(rows(&mut tx, owner).await, changed_rows);

    let json_text = r#"{ "nested" : [null, true], "large" : 9007199254740993 }"#;
    values.insert(
        "OM_FIXTURE_JSON".into(),
        normalize_value("JSON", json_text).unwrap(),
    );
    let mut reformatted = plan(
        &mut tx,
        &directory,
        &actor,
        &id,
        &values,
        &BTreeSet::from(["OM_FIXTURE_JSON".into()]),
    )
    .await;
    reformatted.apply_in(&mut tx).await.unwrap();
    let stored:String=sqlx::query_scalar("SELECT json_value::text FROM sample_properties WHERE samp_id=$1 AND json_value IS NOT NULL").bind(owner).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(
        stored, json_text,
        "The measured native JSON text representation must survive storage"
    );

    // Vocabulary rows are positional; SAMPLE references retain their row by
    // target identity, as observed through the independent native Java API.
    let vocab_assignment:i64=sqlx::query_scalar("SELECT a.id FROM sample_type_property_types a JOIN property_types p ON p.id=a.prty_id WHERE a.saty_id=(SELECT saty_id FROM samples_all WHERE id=$1) AND p.code='OM_FIXTURE_MULTI_VOCAB'").bind(owner).fetch_one(&mut *tx).await.unwrap();
    let refs_before: Vec<_> = changed_rows
        .iter()
        .filter(|r| !r["samp_prop_id"].is_null())
        .cloned()
        .collect();
    let vocab_before: Vec<_> = changed_rows
        .iter()
        .filter(|r| r["stpt_id"] == vocab_assignment)
        .cloned()
        .collect();
    for code in ["OM_FIXTURE_MULTI_SAMPLE", "OM_FIXTURE_MULTI_VOCAB"] {
        values.get_mut(code).unwrap().values.reverse();
    }
    let keys = BTreeSet::from([
        "OM_FIXTURE_MULTI_SAMPLE".into(),
        "OM_FIXTURE_MULTI_VOCAB".into(),
    ]);
    let mut reorder = plan(&mut tx, &directory, &actor, &id, &values, &keys).await;
    assert!(reorder.allocated_ids().is_empty());
    reorder.apply_in(&mut tx).await.unwrap();
    let reordered = rows(&mut tx, owner).await;
    assert_eq!(
        reordered
            .iter()
            .filter(|r| !r["samp_prop_id"].is_null())
            .cloned()
            .collect::<Vec<_>>(),
        refs_before
    );
    let vocab_after: Vec<_> = reordered
        .iter()
        .filter(|r| r["stpt_id"] == vocab_assignment)
        .collect();
    assert_eq!(vocab_after.len(), 2);
    assert_eq!(vocab_after[0]["id"], vocab_before[0]["id"]);
    assert_eq!(vocab_after[0]["cvte_id"], vocab_before[1]["cvte_id"]);
    values
        .get_mut("OM_FIXTURE_MULTI_SAMPLE")
        .unwrap()
        .values
        .truncate(1);
    values
        .get_mut("OM_FIXTURE_MULTI_VOCAB")
        .unwrap()
        .values
        .truncate(1);
    let mut reduce = plan(&mut tx, &directory, &actor, &id, &values, &keys).await;
    assert!(reduce.allocated_ids().is_empty());
    reduce.apply_in(&mut tx).await.unwrap();
    for code in &keys {
        values.insert(code.clone(), original.entity.properties[code].clone());
    }
    let mut expand = plan(&mut tx, &directory, &actor, &id, &values, &keys).await;
    assert_eq!(expand.allocated_ids().len(), 2);
    expand.apply_in(&mut tx).await.unwrap();

    let mut clear = plan(&mut tx, &directory, &actor, &id, &Properties::new(), &all).await;
    clear.apply_in(&mut tx).await.unwrap();
    assert!(rows(&mut tx, owner).await.is_empty());
    let mut insert = plan(&mut tx, &directory, &actor, &id, &values, &all).await;
    assert_eq!(insert.allocated_ids().len(), original_rows.len());
    insert.apply_in(&mut tx).await.unwrap();
    for row in rows(&mut tx, owner).await {
        assert!(!original_rows.iter().any(|r| r["id"] == row["id"]));
        assert_eq!(row["pers_id_author"].as_i64().unwrap().to_string(), actor);
        assert_eq!(row["pers_id_author"], row["pers_id_registerer"]);
    }
    tx.rollback().await.unwrap();
    assert_eq!(
        rows(&mut pool.acquire().await.unwrap(), owner).await,
        original_rows
    );
    pool.close().await;
}

#[tokio::test]
async fn stale_property_plan_rejects_missing_rows_and_savepoint_rollback() {
    let _serial = SERIAL.lock().await;
    let pool = pool().await;
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let mut tx = pool.begin().await.unwrap();
    let id: String =
        sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1' FOR UPDATE NOWAIT")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let current = object_in(&mut tx, &id).await.unwrap().unwrap();
    let values = current.entity.properties;
    let all = values.keys().cloned().collect();
    sqlx::query("SAVEPOINT before_plan")
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut stale = plan(&mut tx, &directory, &actor, &id, &values, &all).await;
    sqlx::query("ROLLBACK TO SAVEPOINT before_plan")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(matches!(
        stale.apply_in(&mut tx).await,
        Err(MutationError::Changed)
    ));
    let mut stale = plan(&mut tx, &directory, &actor, &id, &values, &all).await;
    sqlx::query("DELETE FROM sample_properties WHERE samp_id=$1 AND id=(SELECT min(id) FROM sample_properties WHERE samp_id=$1)").bind(current.technical_id).execute(&mut *tx).await.unwrap();
    assert!(
        matches!(stale.apply_in(&mut tx).await, Err(MutationError::Changed)),
        "A removed planned row must fail before any mutation or allocation"
    );
    sqlx::query("ROLLBACK TO SAVEPOINT before_plan")
        .execute(&mut *tx)
        .await
        .unwrap();
    let current = object_in(&mut tx, &id).await.unwrap().unwrap();
    let validated = validate_in(
        &mut tx,
        &directory,
        ValidationRequest {
            supplied: None,
            actor: &actor,
            now: 0,
            kind: EntityKind::Object,
            type_code: &current.entity.type_code,
            values: &current.entity.properties,
            previous: Some((current.technical_id, &current.entity.properties)),
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE sample_types SET description=coalesce(description,'')||' transient test change' WHERE code=$1").bind(&current.entity.type_code).execute(&mut *tx).await.unwrap();
    assert!(matches!(
        PropertyPlan::prepare_in(
            &mut tx,
            PropertyRequest {
                kind: EntityKind::Object,
                type_code: &current.entity.type_code,
                owner: current.technical_id,
                actor: actor.parse().unwrap(),
                validated: &validated,
                supplied: &all
            }
        )
        .await,
        Err(MutationError::Changed)
    ));
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn collection_and_dataset_property_tables_store_all_native_types_and_unsets() {
    let _serial = SERIAL.lock().await;
    let pool = pool().await;
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let mut tx = pool.begin().await.unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let source = object_in(&mut tx, &id).await.unwrap().unwrap();
    let values = source.entity.properties;
    let supplied = values.keys().cloned().collect();
    for (kind, assignments, sequence, foreign, table, entity_column, record_query) in [
        (
            EntityKind::Collection,
            "experiment_type_property_types",
            "etpt_id_seq",
            "exty_id",
            "experiment_properties",
            "expe_id",
            "SELECT e.id,e.exty_id,e.perm_id,t.code FROM experiments_all e JOIN experiment_types t ON t.id=e.exty_id WHERE t.code='OM_FIXTURE_COLLECTION' AND e.del_id IS NULL ORDER BY e.id LIMIT 1",
        ),
        (
            EntityKind::Dataset,
            "data_set_type_property_types",
            "dstpt_id_seq",
            "dsty_id",
            "data_set_properties",
            "ds_id",
            "SELECT d.id,d.dsty_id,d.code,t.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE t.code='OM_FIXTURE_DATA' AND d.data_set_kind='CONTAINER' AND d.del_id IS NULL ORDER BY d.id LIMIT 1",
        ),
    ] {
        let (owner, type_id, id, type_code): (i64, i64, String, String) =
            sqlx::query_as(sqlx::AssertSqlSafe(record_query))
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        let definition = openmis_compatibility::openbis_7_0::definitions::entity_type_in(
            &mut tx, kind, &type_code,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            definition.entity.assignments.is_empty(),
            "This rollback-only setup requires the seeded empty type"
        );
        // Fixture setup only: reuse the native sample assignment definitions for
        // these otherwise empty types. This is not a metadata activation path.
        let sql = sqlx::AssertSqlSafe(format!(
            "INSERT INTO {assignments}(id,{foreign},prty_id,is_mandatory,pers_id_registerer,ordinal,is_unique) SELECT nextval('{sequence}'),$1,a.prty_id,a.is_mandatory,$2,a.ordinal,a.is_unique FROM sample_type_property_types a JOIN sample_types t ON t.id=a.saty_id WHERE t.code='OM_FIXTURE_RECORD' ORDER BY a.ordinal"
        ));
        sqlx::query(sql)
            .bind(type_id)
            .bind(actor.parse::<i64>().unwrap())
            .execute(&mut *tx)
            .await
            .unwrap();
        let empty = Properties::new();
        let validated = validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                supplied: None,
                actor: &actor,
                now: 0,
                kind,
                type_code: &type_code,
                values: &values,
                previous: Some((owner, &empty)),
            },
        )
        .await
        .unwrap();
        let mut plan = PropertyPlan::prepare_in(
            &mut tx,
            PropertyRequest {
                kind,
                type_code: &type_code,
                owner,
                actor: actor.parse().unwrap(),
                validated: &validated,
                supplied: &supplied,
            },
        )
        .await
        .unwrap();
        assert!(!plan.allocated_ids().is_empty());
        plan.apply_in(&mut tx).await.unwrap();
        let read = match kind {
            EntityKind::Collection => {
                openmis_compatibility::openbis_7_0::research::collection_in(&mut tx, &id)
                    .await
                    .unwrap()
                    .unwrap()
                    .entity
                    .properties
            }
            EntityKind::Dataset => {
                openmis_compatibility::openbis_7_0::datasets::dataset_in(&mut tx, &id)
                    .await
                    .unwrap()
                    .unwrap()
                    .entity
                    .properties
            }
            _ => unreachable!(),
        };
        assert_eq!(read, values);
        let validated = validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                supplied: None,
                actor: &actor,
                now: 0,
                kind,
                type_code: &type_code,
                values: &empty,
                previous: Some((owner, &read)),
            },
        )
        .await
        .unwrap();
        let mut clear = PropertyPlan::prepare_in(
            &mut tx,
            PropertyRequest {
                kind,
                type_code: &type_code,
                owner,
                actor: actor.parse().unwrap(),
                validated: &validated,
                supplied: &supplied,
            },
        )
        .await
        .unwrap();
        clear.apply_in(&mut tx).await.unwrap();
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM {table} WHERE {entity_column}=$1"
        )))
        .bind(owner)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(count, 0);
    }
    tx.rollback().await.unwrap();
    pool.close().await;
}
