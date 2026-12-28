use openmis_compatibility::openbis_7_0::research::{collection_in, object_in};
use openmis_domain::entities::{
    research::Placement,
    values::{Multiplicity, ScalarValue},
};
use serde_json::{Value, json};
use sqlx::{
    ConnectOptions, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;

async fn pool() -> PgPool {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .expect("Explicit native fixture required");
    let options = PgConnectOptions::from_str(&url)
        .unwrap()
        .options([("default_transaction_read_only", "on")])
        .disable_statement_logging();
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("Native fixture connection")
}
fn native_value(value: &ScalarValue) -> Value {
    match value {
        ScalarValue::Null => Value::Null,
        ScalarValue::Text(v)
        | ScalarValue::MultilineText(v)
        | ScalarValue::Integer(v)
        | ScalarValue::Real(v)
        | ScalarValue::Date(v)
        | ScalarValue::Hyperlink(v)
        | ScalarValue::Xml(v)
        | ScalarValue::Json(v)
        | ScalarValue::Object(v) => json!(v),
        ScalarValue::Boolean(v) => json!(v.to_string()),
        ScalarValue::Vocabulary { term_code, .. } => json!(term_code),
        ScalarValue::Timestamp(v) => json!(v.replace('T', " ").replace(".000000Z", " +0000")),
    }
}

#[tokio::test]
async fn properties_match_frozen_native_api_observations_without_numeric_loss() {
    let path = std::env::var("OPENMIS_NATIVE_OBSERVATIONS")
        .expect("Explicit independently captured native observations required");
    let seed: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let native = &seed["cases"]["history"]["record_after_update"];
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let object = object_in(&mut tx, native["permId"]["permId"].as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(object.entity.id, native["permId"]["permId"]);
    assert_eq!(object.entity.code, native["code"]);
    assert_eq!(object.entity.type_code, native["type"]["code"]);
    let properties = native["properties"].as_object().unwrap();
    assert_eq!(object.entity.properties.len(), properties.len());
    for (code, expected) in properties {
        let value = &object.entity.properties[code];
        let mut observed: Vec<Value> = value.values.iter().map(native_value).collect();
        if value.multiplicity == Multiplicity::Single {
            assert_eq!(observed.len(), 1);
            if matches!(value.values[0], ScalarValue::Json(_)) {
                assert_eq!(
                    serde_json::from_str::<Value>(observed[0].as_str().unwrap()).unwrap(),
                    serde_json::from_str::<Value>(expected.as_str().unwrap()).unwrap()
                );
            } else {
                assert_eq!(observed[0], *expected, "Native property {code}");
            }
        } else {
            let mut expected = expected.as_array().unwrap().clone();
            if code.ends_with("ARRAY_INTEGER") || code.ends_with("ARRAY_REAL") {
                expected = expected.into_iter().map(|n| json!(n.to_string())).collect();
            }
            if value.multiplicity == Multiplicity::UnorderedSet {
                observed.sort_by_key(Value::to_string);
                expected.sort_by_key(Value::to_string);
            }
            assert_eq!(observed, expected, "Native array/reference property {code}");
        }
    }
    assert_eq!(
        object.entity.properties["OM_FIXTURE_INTEGER"].values,
        vec![ScalarValue::Integer("9007199254740993".into())]
    );
    assert!(!object.entity.properties.contains_key("OM_FIXTURE_XML"));
    assert_eq!(
        serde_json::from_str::<Value>(object.entity.metadata.as_deref().unwrap()).unwrap(),
        native["metaData"]
    );
    sqlx::query("SET LOCAL TIME ZONE 'America/New_York'")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        object_in(&mut tx, &object.entity.id)
            .await
            .unwrap()
            .unwrap(),
        object
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn empty_values_json_null_and_omission_remain_distinct_after_native_updates() {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let before = object_in(&mut tx, &id).await.unwrap().unwrap();
    sqlx::query("UPDATE sample_properties p SET value='' FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_VARCHAR'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_properties p SET json_value='null'::json FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_JSON'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_properties p SET integer_array_value='{}' FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_ARRAY_INTEGER'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    let empty = object_in(&mut tx, &id).await.unwrap().unwrap();
    assert_eq!(
        empty.entity.properties["OM_FIXTURE_VARCHAR"].values,
        vec![ScalarValue::Text(String::new())]
    );
    assert_eq!(
        empty.entity.properties["OM_FIXTURE_JSON"].values,
        vec![ScalarValue::Json("null".into())]
    );
    assert!(
        empty.entity.properties["OM_FIXTURE_ARRAY_INTEGER"]
            .values
            .is_empty()
    );
    assert_eq!(
        empty.entity.properties["OM_FIXTURE_ARRAY_INTEGER"].multiplicity,
        Multiplicity::OrderedArray
    );
    assert_ne!(before.entity.revision, empty.entity.revision);
    sqlx::query("DELETE FROM sample_properties p USING sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_VARCHAR'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    let absent = object_in(&mut tx, &id).await.unwrap().unwrap();
    assert!(!absent.entity.properties.contains_key("OM_FIXTURE_VARCHAR"));
    assert_ne!(empty.entity.revision, absent.entity.revision);
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(object_in(&mut check, &id).await.unwrap().unwrap(), before);
    check.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn internal_vocabulary_identity_matches_its_definition_namespace() {
    use openmis_compatibility::openbis_7_0::definitions::properties_after;
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let before = object_in(&mut tx, &id).await.unwrap().unwrap();
    sqlx::query("UPDATE controlled_vocabularies SET is_managed_internally=true WHERE id=(SELECT covo_id FROM property_types WHERE code='OM_FIXTURE_CONTROLLEDVOCABULARY')").execute(&mut *tx).await.unwrap();
    let object = object_in(&mut tx, &id).await.unwrap().unwrap();
    let definitions = properties_after(&mut tx, 0, 256).await.unwrap();
    let definition = definitions
        .iter()
        .find(|p| p.entity.code == "OM_FIXTURE_CONTROLLEDVOCABULARY")
        .unwrap();
    let ScalarValue::Vocabulary {
        vocabulary_code, ..
    } = &object.entity.properties["OM_FIXTURE_CONTROLLEDVOCABULARY"].values[0]
    else {
        panic!()
    };
    assert!(vocabulary_code.starts_with('$'));
    assert_eq!(
        Some(vocabulary_code),
        definition.entity.vocabulary_code.as_ref()
    );
    assert_ne!(before.entity.revision, object.entity.revision);
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(object_in(&mut check, &id).await.unwrap().unwrap(), before);
    check.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn native_null_array_members_and_nonfinite_reals_remain_explicit() {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let before = object_in(&mut tx, &id).await.unwrap().unwrap();
    sqlx::query("UPDATE sample_properties p SET integer_array_value=ARRAY[NULL::bigint,9007199254740993] FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_ARRAY_INTEGER'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_properties p SET real_array_value=ARRAY['NaN'::double precision,NULL::double precision,'Infinity'::double precision] FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_ARRAY_REAL'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_properties p SET value='-Infinity' FROM sample_type_property_types a,property_types t WHERE p.samp_id=$1 AND a.id=p.stpt_id AND t.id=a.prty_id AND t.code='OM_FIXTURE_REAL'").bind(before.technical_id).execute(&mut *tx).await.unwrap();
    let mapped = object_in(&mut tx, &id).await.unwrap().unwrap();
    assert_eq!(
        mapped.entity.properties["OM_FIXTURE_ARRAY_INTEGER"].values,
        vec![
            ScalarValue::Null,
            ScalarValue::Integer("9007199254740993".into())
        ]
    );
    assert_eq!(
        mapped.entity.properties["OM_FIXTURE_ARRAY_REAL"].values,
        vec![
            ScalarValue::Real("NaN".into()),
            ScalarValue::Null,
            ScalarValue::Real("Infinity".into())
        ]
    );
    assert_eq!(
        mapped.entity.properties["OM_FIXTURE_REAL"].values,
        vec![ScalarValue::Real("-Infinity".into())]
    );
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(object_in(&mut check, &id).await.unwrap().unwrap(), before);
    check.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn all_native_placements_keep_scope_container_type_and_attribution() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let rows=sqlx::query("SELECT id,perm_id,code,space_id,proj_id,expe_id,samp_id_part_of,pers_id_registerer::text AS actor FROM samples_all ORDER BY id").fetch_all(&mut *tx).await.unwrap();
    assert!(rows.len() >= 10);
    for row in rows {
        let mapped = object_in(&mut tx, row.get("perm_id"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(mapped.technical_id, row.get::<i64, _>("id"));
        assert_eq!(
            mapped.scope.space_id,
            row.get::<Option<i64>, _>("space_id").map(|v| v.to_string())
        );
        assert_eq!(
            mapped.scope.project_id,
            row.get::<Option<i64>, _>("proj_id").map(|v| v.to_string())
        );
        assert_eq!(
            mapped.entity.created.actor_id,
            row.get::<String, _>("actor")
        );
        assert_eq!(
            mapped.entity.container.is_some(),
            row.get::<Option<i64>, _>("samp_id_part_of").is_some()
        );
        match row.get::<&str, _>("code") {
            "SHARED" => assert_eq!(mapped.entity.placement, Placement::Shared),
            "REF_ONE" => assert!(matches!(mapped.entity.placement, Placement::Space(_))),
            "PROJECT_RECORD" => {
                assert!(matches!(mapped.entity.placement, Placement::Project { .. }))
            }
            "OM1" => assert!(matches!(
                mapped.entity.placement,
                Placement::Collection { .. }
            )),
            "COMPONENT" => assert!(mapped.entity.container.is_some()),
            _ => {}
        }
        assert!(mapped.entity.deletion.deletion_id.is_none());
        assert!(!mapped.entity.revision.is_empty());
    }
    let rows=sqlx::query("SELECT e.id,e.perm_id,e.code,p.perm_id AS project,p.id AS project_key,p.space_id FROM experiments_all e JOIN projects p ON p.id=e.proj_id ORDER BY e.id").fetch_all(&mut *tx).await.unwrap();
    assert!(rows.len() >= 2);
    for row in rows {
        let mapped = collection_in(&mut tx, row.get("perm_id"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(mapped.technical_id, row.get::<i64, _>("id"));
        assert_eq!(mapped.entity.project, row.get::<String, _>("project"));
        assert_eq!(mapped.entity.code, row.get::<String, _>("code"));
        assert_eq!(
            mapped.scope.space_id,
            Some(row.get::<i64, _>("space_id").to_string())
        );
        assert_eq!(
            mapped.scope.project_id,
            Some(row.get::<i64, _>("project_key").to_string())
        );
    }
    assert!(object_in(&mut tx, "OM1").await.unwrap().is_none());
    assert!(
        collection_in(&mut tx, "' OR true --")
            .await
            .unwrap()
            .is_none()
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}
