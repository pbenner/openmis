use openmis_compatibility::openbis_7_0::definitions::{
    entity_type_in, properties_after, terms_after, types_after, vocabularies_after,
};
use openmis_domain::metadata::definitions::{EntityKind, Requirement};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;
async fn pool() -> PgPool {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .expect("Explicit isolated native fixture required");
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
#[tokio::test]
async fn type_property_and_assignment_inventory_matches_independent_native_catalog() {
    let oracle: Value = serde_json::from_slice(
        &std::fs::read(std::env::var("OPENMIS_NATIVE_CATALOG").unwrap()).unwrap(),
    )
    .unwrap();
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    for (kind, table) in [
        (EntityKind::Object, "sample_types"),
        (EntityKind::Collection, "experiment_types"),
        (EntityKind::Dataset, "data_set_types"),
    ] {
        let native = oracle[table].as_array().unwrap();
        let mapped = types_after(&mut tx, kind, 0, 256).await.unwrap();
        assert_eq!(native.len(), mapped.len());
        for expected in native {
            let actual = mapped
                .iter()
                .find(|t| t.technical_id == expected["id"].as_i64().unwrap())
                .unwrap();
            assert_eq!(actual.entity.kind, kind);
            assert_eq!(actual.entity.code, expected["code"]);
            assert_eq!(
                actual.entity.description.as_deref(),
                expected["description"].as_str()
            );
            assert_eq!(
                actual.entity.internal,
                expected["is_managed_internally"].as_bool().unwrap()
            );
            let metadata = actual
                .entity
                .metadata
                .as_deref()
                .map(|s| serde_json::from_str::<Value>(s).unwrap())
                .unwrap_or(Value::Null);
            assert_eq!(metadata, expected["meta_data"]);
            assert_eq!(
                entity_type_in(&mut tx, kind, &actual.entity.code)
                    .await
                    .unwrap()
                    .as_ref(),
                Some(actual)
            );
        }
    }
    let properties = properties_after(&mut tx, 0, 256).await.unwrap();
    assert_eq!(
        properties.len(),
        oracle["property_types"].as_array().unwrap().len()
    );
    for native in oracle["property_types"].as_array().unwrap() {
        let actual = properties
            .iter()
            .find(|p| p.technical_id == native["id"].as_i64().unwrap())
            .unwrap();
        assert_eq!(actual.entity.code, native["code"]);
        assert_eq!(actual.entity.multivalued, native["is_multi_value"]);
        assert_eq!(actual.entity.label, native["label"]);
        assert_eq!(actual.entity.description, native["description"]);
        let datatype = oracle["data_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == native["daty_id"])
            .unwrap();
        assert_eq!(actual.entity.datatype, datatype["code"]);
    }
    let record = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap();
    let assignments = oracle["sample_type_property_types"].as_array().unwrap();
    assert_eq!(record.entity.assignments.len(), assignments.len());
    let annotations: Vec<_> = properties
        .iter()
        .flat_map(|p| &p.entity.annotations)
        .collect();
    let native_annotations=sqlx::query("SELECT perm_id,predicate_accession_id,descriptor_accession_id FROM semantic_annotations WHERE prty_id IS NOT NULL ORDER BY id").fetch_all(&mut *tx).await.unwrap();
    assert!(!native_annotations.is_empty());
    assert_eq!(annotations.len(), native_annotations.len());
    for row in native_annotations {
        let annotation = annotations
            .iter()
            .find(|a| a.id == row.get::<String, _>("perm_id"))
            .unwrap();
        assert_eq!(
            annotation.predicate_accession,
            row.get::<Option<String>, _>("predicate_accession_id")
        );
        assert_eq!(
            annotation.descriptor_accession,
            row.get::<Option<String>, _>("descriptor_accession_id")
        );
    }
    assert!(
        record
            .entity
            .requirements
            .iter()
            .any(|r| matches!(r,Requirement::GeneratedCode{prefix} if prefix=="OM"))
    );
    assert!(
        record
            .entity
            .requirements
            .iter()
            .any(|r| matches!(r, Requirement::UniqueProperty { .. }))
    );
    for native in assignments {
        let actual = record
            .entity
            .assignments
            .iter()
            .find(|a| a.id == native["id"].as_i64().unwrap())
            .unwrap();
        assert_eq!(actual.required, native["is_mandatory"]);
        assert_eq!(actual.ordinal, native["ordinal"].as_i64().unwrap());
        assert_eq!(actual.section.as_deref(), native["section"].as_str());
        assert_eq!(actual.visible, native["is_displayed"]);
        assert_eq!(actual.editable, native["is_shown_edit"]);
        assert_eq!(actual.unique, native["is_unique"]);
    }
    assert!(
        types_after(&mut tx, EntityKind::Object, 0, 257)
            .await
            .is_err()
    );
    assert!(properties_after(&mut tx, 0, 0).await.is_err());
    assert!(
        entity_type_in(&mut tx, EntityKind::Object, "' OR true --")
            .await
            .unwrap()
            .is_none()
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn vocabularies_keep_labels_official_order_and_source_uri_without_invented_metadata() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let vocabularies = vocabularies_after(&mut tx, 0, 256).await.unwrap();
    assert!(!vocabularies.is_empty());
    for vocabulary in vocabularies {
        let row = sqlx::query(
            "SELECT code,description,source_uri FROM controlled_vocabularies WHERE id=$1",
        )
        .bind(vocabulary.technical_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(
            vocabulary.entity.description,
            row.get::<Option<String>, _>("description")
        );
        assert_eq!(
            vocabulary.entity.source_uri,
            row.get::<Option<String>, _>("source_uri")
        );
        let terms = terms_after(&mut tx, &vocabulary.entity.code, 0, 256)
            .await
            .unwrap();
        let native=sqlx::query("SELECT id,code,label,description,ordinal,is_official FROM controlled_vocabulary_terms WHERE covo_id=$1 ORDER BY id").bind(vocabulary.technical_id).fetch_all(&mut *tx).await.unwrap();
        assert_eq!(terms.len(), native.len());
        for (term, row) in terms.iter().zip(native) {
            assert_eq!(term.technical_id, row.get::<i64, _>("id"));
            assert_eq!(term.entity.code, row.get::<String, _>("code"));
            assert_eq!(term.entity.label, row.get::<Option<String>, _>("label"));
            assert_eq!(
                term.entity.description,
                row.get::<Option<String>, _>("description")
            );
            assert_eq!(term.entity.ordinal, row.get::<i64, _>("ordinal"));
            assert_eq!(term.entity.official, row.get::<bool, _>("is_official"));
        }
    }
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn native_script_source_is_only_evidence_and_availability_changes_the_type_revision() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let before = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap();
    let source = "raise AssertionError('This fixture source must never execute')";
    let id:i64=sqlx::query_scalar("INSERT INTO scripts(id,name,script_type,script,pers_id_registerer,entity_kind,plugin_type,is_available) VALUES(nextval('script_id_seq'),'openmis_unverified_fixture','ENTITY_VALIDATION',$1,(SELECT id FROM persons WHERE user_id='fixture_admin'),'SAMPLE','JYTHON',true) RETURNING id")
        .bind(source).fetch_one(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_types SET validation_script_id=$1 WHERE id=$2")
        .bind(id)
        .bind(before.technical_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let with_script = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap();
    let behavior = with_script
        .entity
        .requirements
        .iter()
        .find_map(|r| {
            if let Requirement::ValidationScript(b) = r {
                Some(b)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(behavior.source, source);
    assert_eq!(behavior.technical_id, id);
    assert_eq!(behavior.plugin_type, "JYTHON");
    assert!(behavior.available);
    assert_eq!(behavior.source_sha256.len(), 64);
    assert_ne!(before.entity.revision, with_script.entity.revision);
    sqlx::query("UPDATE scripts SET is_available=false WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let unavailable = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap();
    assert_ne!(unavailable.entity.revision, with_script.entity.revision);
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(
        entity_type_in(&mut check, EntityKind::Object, "OM_FIXTURE_RECORD")
            .await
            .unwrap()
            .unwrap(),
        before
    );
    check.rollback().await.unwrap();
    pool.close().await;
}
