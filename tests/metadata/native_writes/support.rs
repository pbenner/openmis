use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    model_projection::{SourceSemantics, project},
};
use openmis_domain::metadata::{bundle::ModelBundle, preview::*};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{
    ConnectOptions, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeMap, fs, path::PathBuf, str::FromStr};
pub const BUDGET: usize = 64 * 1024 * 1024;
pub struct Fixture {
    pub pool: PgPool,
    pub access: AccessDirectory,
    pub actor: String,
    pub observer: String,
    pub prefix: String,
    pub targets: Vec<TargetDefinition>,
    pub oracle: Value,
}
fn input(name: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os(name).expect("Explicit isolated fixture required"));
    assert!(path.is_absolute());
    path
}
pub async fn fixture() -> Fixture {
    let manifest: Value =
        serde_json::from_slice(&fs::read(input("OPENMIS_MODEL_WRITE_FIXTURE")).unwrap()).unwrap();
    assert_eq!(manifest["state"], "ready");
    assert_eq!(manifest["fixture_only"], true);
    assert_eq!(manifest["native_database"], "openmis_model_native");
    assert_eq!(manifest["native_writer"], "model_writer");
    assert_eq!(manifest["reference_before"], manifest["reference_after"]);
    let path = PathBuf::from(manifest["native_url_file"].as_str().unwrap());
    assert!(path.is_absolute());
    let options = PgConnectOptions::from_str(fs::read_to_string(path).unwrap().trim())
        .unwrap()
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .unwrap();
    let identity: (String, String) = sqlx::query_as("SELECT current_database(),current_user::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        identity,
        ("openmis_model_native".into(), "model_writer".into())
    );
    let oracle_path = input("OPENMIS_MODEL_NATIVE_LIFECYCLE");
    let oracle: Value = serde_json::from_slice(&fs::read(&oracle_path).unwrap()).unwrap();
    assert_eq!(oracle["state"], "observed");
    assert_eq!(oracle["fixture_only"], true);
    let script = fs::read(
        oracle_path
            .parent()
            .unwrap()
            .join("model_native_lifecycle_observations.py"),
    )
    .unwrap();
    assert_eq!(
        oracle["oracle_sha256"],
        format!("{:x}", Sha256::digest(script))
    );
    assert_eq!(oracle["native_after"], manifest["reference_after"]);
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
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
    let suffix: String =
        sqlx::query_scalar("SELECT upper(replace(gen_random_uuid()::text,'-',''))")
            .fetch_one(&pool)
            .await
            .unwrap();
    let prefix = format!("OM_WRITE_{suffix}_");
    // Synthetic names isolate repeated adapter tests. This is not a reviewed
    // source release and is never published into an application catalog.
    let raw = include_str!("../../../fixtures/metadata/second-provider.bundle.json")
        .replace("QUALITY_SCORE", "QUALITY_Z_SCORE")
        .replace("QUALITY_STAGE", "QUALITY_A_STAGE")
        .replace("QUALITY_", &prefix);
    let bundle: ModelBundle = serde_json::from_str(&raw).unwrap();
    let mut targets = project(&bundle, SourceSemantics::NativeDeclarations).unwrap();
    for d in &mut targets {
        match d.key.kind {
            DefinitionKind::Object => d.native["prefix"] = json!("S"),
            DefinitionKind::Assignment => {
                let score = d.key.code.ends_with("Z_SCORE");
                d.native["ordinal"] = if score { json!(6) } else { Value::Null };
                d.native["unique"] = json!(score);
                d.native["visible_in_edit"] = json!(false);
            }
            DefinitionKind::Vocabulary => {
                d.native["url_template"] = json!(format!("urn:openmis:fixture:{prefix}"))
            }
            DefinitionKind::Term => d.native["ordinal"] = Value::Null,
            _ => {}
        }
    }
    targets
        .iter_mut()
        .rfind(|d| d.key.kind == DefinitionKind::Term)
        .unwrap()
        .native["official"] = json!(false);
    let assignments: Vec<_> = targets
        .iter()
        .filter(|d| d.key.kind == DefinitionKind::Assignment)
        .cloned()
        .collect();
    for (kind, name, native) in [
        (
            DefinitionKind::Collection,
            "collection",
            json!({"description":"Synthetic collection","validation_behavior":null}),
        ),
        (
            DefinitionKind::Dataset,
            "dataset",
            json!({"description":"Synthetic dataset","validation_behavior":null,"main_path":null,"main_pattern":null}),
        ),
    ] {
        let code = format!("{prefix}{}", name.to_uppercase());
        targets.push(TargetDefinition {
            key: DefinitionKey {
                kind,
                code: code.clone(),
                owner: None,
            },
            native,
            constraints: Constraints::default(),
        });
        for mut d in assignments.clone() {
            d.key.owner = Some(format!("{name}:{code}"));
            targets.push(d);
        }
    }
    Fixture {
        pool,
        access,
        actor,
        observer,
        prefix,
        targets,
        oracle,
    }
}
pub async fn snapshot(c: &mut PgConnection, prefix: &str) -> BTreeMap<String, Vec<Value>> {
    let mut result = BTreeMap::new();
    for table in [
        "sample_types",
        "experiment_types",
        "data_set_types",
        "property_types",
        "controlled_vocabularies",
    ] {
        let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT to_jsonb(t) FROM {table} t WHERE starts_with(code,$1) ORDER BY code"
        )))
        .bind(prefix)
        .fetch_all(&mut *c)
        .await
        .unwrap();
        result.insert(table.into(), rows);
    }
    for (table, parent, foreign) in [
        ("sample_type_property_types", "sample_types", "saty_id"),
        (
            "experiment_type_property_types",
            "experiment_types",
            "exty_id",
        ),
        ("data_set_type_property_types", "data_set_types", "dsty_id"),
        (
            "controlled_vocabulary_terms",
            "controlled_vocabularies",
            "covo_id",
        ),
    ] {
        let rows=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT to_jsonb(t) FROM {table} t JOIN {parent} p ON p.id=t.{foreign} WHERE starts_with(p.code,$1) ORDER BY t.ordinal,t.id")))
            .bind(prefix).fetch_all(&mut *c).await.unwrap();
        result.insert(table.into(), rows);
    }
    result
}
pub fn compare_defaults(actual: &BTreeMap<String, Vec<Value>>, oracle: &Value) {
    for (table, fields) in [
        (
            "sample_types",
            vec![
                "meta_data",
                "is_listable",
                "part_of_depth",
                "is_subcode_unique",
                "inherit_properties",
                "generated_from_depth",
                "show_parent_metadata",
                "validation_script_id",
                "is_managed_internally",
                "is_auto_generated_code",
                "generated_code_prefix",
            ],
        ),
        (
            "experiment_types",
            vec!["meta_data", "validation_script_id", "is_managed_internally"],
        ),
        (
            "data_set_types",
            vec![
                "meta_data",
                "main_ds_path",
                "main_ds_pattern",
                "deletion_disallow",
                "validation_script_id",
                "is_managed_internally",
            ],
        ),
        (
            "controlled_vocabularies",
            vec!["is_chosen_from_list", "is_managed_internally"],
        ),
    ] {
        for field in fields {
            assert_eq!(
                actual[table][0][field], oracle["created"][table][0][field],
                "{table}.{field}"
            );
        }
    }
    for table in [
        "sample_type_property_types",
        "experiment_type_property_types",
        "data_set_type_property_types",
    ] {
        for i in 0..2 {
            for field in [
                "ordinal",
                "is_unique",
                "is_mandatory",
                "is_shown_edit",
                "show_raw_value",
                "script_id",
                "pattern",
                "pattern_type",
                "pattern_regex",
                "is_managed_internally",
                "is_managed_internally_namespace",
            ] {
                assert_eq!(
                    actual[table][i][field], oracle["created"][table][i][field],
                    "{table}[{i}].{field}"
                );
            }
        }
    }
    assert_eq!(
        actual["sample_type_property_types"][0]["is_displayed"],
        oracle["created"]["sample_type_property_types"][0]["is_displayed"]
    );
    for row in &actual["property_types"] {
        assert_eq!(
            row["meta_data"],
            oracle["created"]["property_types"][1]["meta_data"]
        );
    }
    for row in &actual["controlled_vocabulary_terms"] {
        assert_eq!(
            row["ordinal"],
            oracle["created"]["controlled_vocabulary_terms"][0]["ordinal"]
        );
    }
}
