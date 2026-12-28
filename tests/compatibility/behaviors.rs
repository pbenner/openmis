use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{
        CodeGeneration, ValidationRequest, generated_code_candidate_in, normalize_value,
        validate_in,
    },
    definitions::entity_type_in,
    research::object_in,
};
use openmis_domain::{
    entities::values::{Multiplicity, Properties, PropertyValue, ScalarValue},
    metadata::{
        definitions::EntityKind,
        validation::{Reason, validate_shape},
    },
};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;

async fn pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(
                &std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                    .expect("Explicit native fixture required"),
            )
            .unwrap()
            .disable_statement_logging(),
        )
        .await
        .unwrap()
}
fn scalar(value: &ScalarValue) -> Value {
    match value {
        ScalarValue::Null => Value::Null,
        ScalarValue::Boolean(v) => Value::String(v.to_string()),
        ScalarValue::Integer(v)
        | ScalarValue::Real(v)
        | ScalarValue::Text(v)
        | ScalarValue::MultilineText(v)
        | ScalarValue::Date(v)
        | ScalarValue::Timestamp(v)
        | ScalarValue::Hyperlink(v)
        | ScalarValue::Xml(v)
        | ScalarValue::Json(v) => Value::String(v.clone()),
        _ => panic!("Separate native reference tests cover these kinds"),
    }
}

#[test]
fn normalization_matches_actual_native_api_acceptance_and_values() {
    let rows: Value = serde_json::from_slice(
        &std::fs::read(
            std::env::var("OPENMIS_NATIVE_VALIDATION_OBSERVATIONS")
                .expect("Independent native create/get/delete evidence required"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 77);
    for row in rows.as_array().unwrap() {
        let datatype = row["datatype"].as_str().unwrap();
        let actual = normalize_value(datatype, row["input"].as_str().unwrap());
        if row["accepted"] == false {
            assert!(actual.is_err(), "Native rejected {}", row["id"]);
        } else if row["property_present"] == false {
            assert_eq!(
                actual.unwrap_err().reason,
                Reason::UnrepresentableEmpty,
                "{}",
                row["id"]
            );
        } else {
            let actual = actual.unwrap_or_else(|e| panic!("{}: {e:?}", row["id"]));
            let expected = &row["normalized"];
            if actual.multiplicity == Multiplicity::Single {
                assert_eq!(scalar(&actual.values[0]), *expected, "{}", row["id"]);
            } else {
                let expected: Vec<_> = expected
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| {
                        if v.is_number() {
                            Value::String(v.to_string())
                        } else {
                            v.clone()
                        }
                    })
                    .collect();
                assert_eq!(
                    actual.values.iter().map(scalar).collect::<Vec<_>>(),
                    expected,
                    "{}",
                    row["id"]
                );
            }
        }
    }
}

#[test]
fn real_normalization_matches_one_thousand_measured_java_edge_cases() {
    let rows: Value = serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/real-validation-observations.json"
    ))
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1000);
    for row in rows.as_array().unwrap() {
        assert_eq!(row["accepted"], true);
        let value = normalize_value("REAL", row["input"].as_str().unwrap()).unwrap();
        assert_eq!(scalar(&value.values[0]), row["normalized"], "{}", row["id"]);
    }
}

#[tokio::test]
async fn generated_codes_match_native_creation_and_do_not_reserve_or_allocate() {
    let observation: Value = serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/generated-code-observation.json"
    ))
    .unwrap();
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let before: Vec<String> = sqlx::query_scalar("SELECT code FROM samples_all ORDER BY id")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let observed: Vec<_> = observation["before"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        before, observed,
        "A changed fixture needs fresh native code-generation evidence"
    );
    let candidate = generated_code_candidate_in(
        &mut tx,
        "OM_FIXTURE_RECORD",
        CodeGeneration::ContinuousByPrefix,
    )
    .await
    .unwrap();
    assert_eq!(candidate, observation["record"]["code"]);
    assert_eq!(
        generated_code_candidate_in(&mut tx, "OM_FIXTURE_RECORD", CodeGeneration::Unverified)
            .await
            .unwrap_err()
            .reason,
        Reason::UnverifiedBehavior
    );
    assert_eq!(
        generated_code_candidate_in(
            &mut tx,
            "OM_FIXTURE_RECORD",
            CodeGeneration::ContinuousByPrefix
        )
        .await
        .unwrap(),
        candidate
    );
    sqlx::query("UPDATE samples_all SET code='OM2147483647' WHERE code='OM1'")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        generated_code_candidate_in(
            &mut tx,
            "OM_FIXTURE_RECORD",
            CodeGeneration::ContinuousByPrefix
        )
        .await
        .unwrap_err()
        .reason,
        Reason::InvalidValue
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn shape_checks_required_internal_ancestry_types_and_unknown_behavior() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let mut definition = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap()
        .entity;
    let values = Properties::new();
    validate_shape(&definition, &values, None).unwrap();
    let index = definition
        .assignments
        .iter()
        .position(|a| a.definition.code == "OM_FIXTURE_INTEGER")
        .unwrap();
    definition.assignments[index].required = true;
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::MissingRequired
    );
    let mut values = Properties::from([(
        "OM_FIXTURE_INTEGER".into(),
        normalize_value("INTEGER", "9007199254740993").unwrap(),
    )]);
    validate_shape(&definition, &values, None).unwrap();
    definition.internal = true;
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::Protected
    );
    definition.internal = false;
    definition.ancestry.push("UNVERIFIED_BASE".into());
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::UnverifiedAncestry
    );
    definition.ancestry.clear();
    definition.assignments[index].internal = true;
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::Protected
    );
    validate_shape(&definition, &values, Some(&values)).unwrap();
    definition.assignments[index].internal = false;
    definition.assignments[index].pattern_regex = Some(".*".into());
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::UnverifiedBehavior
    );
    definition.assignments[index].pattern_regex = None;
    values.get_mut("OM_FIXTURE_INTEGER").unwrap().values = vec![ScalarValue::Text("7".into())];
    assert_eq!(
        validate_shape(&definition, &values, None)
            .unwrap_err()
            .reason,
        Reason::TypeMismatch
    );
    values.insert(
        "unknown".into(),
        normalize_value("VARCHAR", "value").unwrap(),
    );
    assert!(validate_shape(&definition, &values, None).is_err());
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn native_reference_access_type_vocabulary_uniqueness_and_validation_are_rechecked() {
    let pool = pool().await;
    let directory = AccessDirectory::new(pool.clone(), true);
    let mut tx = pool.begin().await.unwrap();
    let actor: String =
        sqlx::query_scalar("SELECT id::text FROM persons WHERE user_id='fixture_admin'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let object = object_in(&mut tx, &id).await.unwrap().unwrap();
    let mut values = object.entity.properties.clone();
    let mut request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: Some((object.technical_id, &object.entity.properties)),
    };
    validate_in(&mut tx, &directory, request).await.unwrap();
    request.previous = None;
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::UniqueConflict
    );
    let definition = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap()
        .entity;
    for assignment in definition.assignments.iter().filter(|a| a.unique) {
        values.remove(&assignment.definition.code);
    }
    let reference = definition
        .assignments
        .iter()
        .find(|a| a.definition.datatype == "SAMPLE" && !a.definition.multivalued)
        .unwrap();
    values.insert(
        reference.definition.code.clone(),
        PropertyValue {
            native_datatype: "SAMPLE".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::Object("absent-or-hidden".into())],
        },
    );
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::ReferenceUnavailable
    );
    // A reference-type denial must not decode unrelated target properties or
    // expose their validation failures before checking access/type/deletion.
    sqlx::query("UPDATE sample_properties SET value='invalid-native-timestamp' WHERE samp_id=$1 AND stpt_id IN (SELECT a.id FROM sample_type_property_types a JOIN property_types p ON p.id=a.prty_id WHERE p.code='OM_FIXTURE_TIMESTAMP')")
        .bind(object.technical_id).execute(&mut *tx).await.unwrap();
    values.get_mut(&reference.definition.code).unwrap().values =
        vec![ScalarValue::Object(id.clone())];
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::ReferenceUnavailable
    );
    values.remove(&reference.definition.code);
    values.insert(
        "OM_FIXTURE_INTEGER".into(),
        PropertyValue {
            native_datatype: "INTEGER".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::Integer("9223372036854775808".into())],
        },
    );
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::InvalidValue
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[test]
fn malformed_or_unverified_formats_cannot_bypass_typed_validation() {
    for (kind, input) in [
        ("VARCHAR", "embedded\0zero"),
        ("XML", "<one/><two/>"),
        ("XML", "<a wrong='1' wrong='2'/>"),
        ("XML", "<a>&unknown;</a>"),
        ("JSON", "{\"x\":1}tail"),
        ("ARRAY_INTEGER", "[1.1]"),
        ("ARRAY_REAL", "[true]"),
        ("HYPERLINK", "https://example.invalid/%xx"),
        ("TIMESTAMP", "2026-01-01T00:00:00.001Z"),
    ] {
        assert!(normalize_value(kind, input).is_err(), "{kind}");
    }
    assert_eq!(
        normalize_value(
            "XML",
            "<!DOCTYPE root SYSTEM 'https://example.invalid/a'><root/>"
        )
        .unwrap_err()
        .reason,
        Reason::UnverifiedBehavior
    );
    assert_eq!(
        normalize_value("ARRAY_STRING", "[\"\",null]")
            .unwrap()
            .values,
        vec![ScalarValue::Text(String::new()), ScalarValue::Null]
    );
    assert_eq!(
        normalize_value("VARCHAR", &"a".repeat(1_048_577))
            .unwrap_err()
            .reason,
        Reason::Budget
    );
}

#[tokio::test]
async fn live_target_types_terms_and_actor_revocation_fail_without_revealing_targets() {
    let pool = pool().await;
    let directory = AccessDirectory::new(pool.clone(), true);
    let mut tx = pool.begin().await.unwrap();
    let actor: String =
        sqlx::query_scalar("SELECT id::text FROM persons WHERE user_id='fixture_admin'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let definition = entity_type_in(&mut tx, EntityKind::Object, "OM_FIXTURE_RECORD")
        .await
        .unwrap()
        .unwrap()
        .entity;
    let reference = definition
        .assignments
        .iter()
        .find(|a| a.definition.datatype == "SAMPLE" && !a.definition.multivalued)
        .unwrap();
    let object = object_in(&mut tx, &id).await.unwrap().unwrap();
    let mut values = Properties::from([(
        reference.definition.code.clone(),
        object.entity.properties[&reference.definition.code].clone(),
    )]);
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    validate_in(&mut tx, &directory, request).await.unwrap();
    sqlx::query("UPDATE property_types SET saty_prop_id=(SELECT id FROM sample_types WHERE code<>$2 ORDER BY id LIMIT 1) WHERE code=$1")
        .bind(&reference.definition.code).bind(reference.definition.reference_type_code.as_deref().unwrap()).execute(&mut *tx).await.unwrap();
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::ReferenceUnavailable
    );
    values.clear();
    let vocabulary = definition
        .assignments
        .iter()
        .find(|a| a.definition.datatype == "CONTROLLEDVOCABULARY" && !a.definition.multivalued)
        .unwrap();
    values.insert(
        vocabulary.definition.code.clone(),
        PropertyValue {
            native_datatype: "CONTROLLEDVOCABULARY".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::Vocabulary {
                vocabulary_code: vocabulary.definition.vocabulary_code.clone().unwrap(),
                term_code: "missing-term".into(),
            }],
        },
    );
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::ReferenceUnavailable
    );
    values.clear();
    let request = ValidationRequest {
        supplied: None,
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: "OM_FIXTURE_RECORD",
        values: &values,
        previous: None,
    };
    validate_in(&mut tx, &directory, request).await.unwrap();
    sqlx::query("UPDATE persons SET is_active=false WHERE id::text=$1")
        .bind(&actor)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        validate_in(&mut tx, &directory, request)
            .await
            .unwrap_err()
            .reason,
        Reason::ReferenceUnavailable
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}
