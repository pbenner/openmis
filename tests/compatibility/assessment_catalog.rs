use openmis_compatibility::assessment::{
    AssessmentError, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;
async fn pool(suffix: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            std::env::var(format!("OPENMIS_NATIVE_{suffix}_URL"))
                .expect("Isolated native fixture required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
fn binding(suffix: &str) -> DatabaseBinding {
    DatabaseBinding {
        database: std::env::var(format!("OPENMIS_NATIVE_{suffix}_DATABASE")).unwrap(),
        system_identifier: std::env::var(format!("OPENMIS_NATIVE_{suffix}_SYSTEM_IDENTIFIER"))
            .unwrap(),
    }
}
fn limits() -> CatalogLimits {
    CatalogLimits {
        max_rows: 4096,
        max_bytes: 16_777_216,
        deadline: Duration::from_secs(30),
    }
}
async fn mutable_state(pool: &PgPool) -> serde_json::Value {
    sqlx::query_scalar("SELECT jsonb_build_object('sequences',(SELECT jsonb_agg(to_jsonb(s) ORDER BY s.sequencename) FROM pg_sequences s WHERE schemaname='public'),'prepared',(SELECT jsonb_agg(to_jsonb(p) ORDER BY gid) FROM pg_prepared_xacts p WHERE database=current_database()))").fetch_one(pool).await.unwrap()
}
#[tokio::test]
async fn native_catalog_matches_frozen_schema_and_preserves_sequences_and_prepared_work() {
    let profile = Profile::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/compatibility-profile.json"
    ))
    .unwrap();
    for name in ["main", "messages", "pathinfo"] {
        let fixture: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../fixtures/openbis-7.0.0/assessment-observation.json"
        ))
        .unwrap();
        let database = fixture["databases"][name]["observed_database"]
            .as_str()
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(
                std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                    .expect("Original native reference required")
                    .parse::<PgConnectOptions>()
                    .unwrap()
                    .database(database)
                    .options([("default_transaction_read_only", "on")])
                    .disable_statement_logging(),
            )
            .await
            .unwrap();
        let native_binding = DatabaseBinding {
            database: database.into(),
            system_identifier: fixture["databases"][name]["observed_cluster"]
                .as_str()
                .unwrap()
                .into(),
        };
        let before = mutable_state(&pool).await;
        let reader = CatalogReader::new(pool.clone(), native_binding, limits()).unwrap();
        let observed = reader.inspect().await.unwrap();
        assert_eq!(observed.configured_database, observed.observed_database);
        assert_eq!(observed.configured_cluster, observed.observed_cluster);
        assert_eq!(observed.revision, profile.databases[name].revision);
        assert!(observed.residual_materials.is_empty());
        for (category, expected) in &profile.databases[name].catalog {
            assert_eq!(
                observed.catalog.get(category),
                Some(expected),
                "{name}/{category}"
            );
        }
        assert_eq!(
            observed.catalog.len(),
            profile.databases[name].catalog.len()
        );
        assert_eq!(mutable_state(&pool).await, before);
    }
}
#[tokio::test]
async fn native_catalog_enforces_scan_and_byte_budgets() {
    let pool = pool("MAIN").await;
    for budget in [
        CatalogLimits {
            max_rows: 1,
            ..limits()
        },
        CatalogLimits {
            max_bytes: 1024,
            ..limits()
        },
    ] {
        let reader = CatalogReader::new(pool.clone(), binding("MAIN"), budget).unwrap();
        assert_eq!(
            reader.inspect().await.unwrap_err(),
            AssessmentError::Capacity
        );
    }
}
#[tokio::test]
async fn native_catalog_retains_observed_identity_for_actionable_binding_diagnostics() {
    let pool = pool("MESSAGES").await;
    let mut configured = binding("MESSAGES");
    configured.database = "wrong_database".into();
    configured.system_identifier = "wrong_cluster".into();
    let observed = CatalogReader::new(pool, configured, limits())
        .unwrap()
        .inspect()
        .await
        .unwrap();
    assert_ne!(observed.configured_database, observed.observed_database);
    assert_ne!(observed.configured_cluster, observed.observed_cluster);
}

#[tokio::test]
async fn restored_schema_variations_are_reported_without_silent_normalization() {
    let profile = Profile::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/compatibility-profile.json"
    ))
    .unwrap();
    let observed = CatalogReader::new(pool("MAIN").await, binding("MAIN"), limits())
        .unwrap()
        .inspect()
        .await
        .unwrap();
    let differences: Vec<_> = observed
        .catalog
        .iter()
        .filter(|(k, v)| profile.databases["main"].catalog.get(*k) != Some(*v))
        .map(|(k, _)| k.as_str())
        .collect();
    // pg_dump/reload rewrote 15 domain CHECK expression casts. Assessment must
    // retain that discrepancy until a separately evidenced profile qualifies it.
    assert_eq!(differences, ["constraints"]);
}

#[tokio::test]
async fn required_native_rules_are_discovered_without_execution_or_persistent_changes() {
    use openmis_compatibility::assessment::required_behaviors_in;
    let pool = pool("MAIN").await;
    let mut tx = pool.begin().await.unwrap();
    let before = required_behaviors_in(&mut tx).await.unwrap();
    assert!(before.contains("datatype:JSON"));
    assert!(before.contains("datatype:ARRAY_REAL"));
    sqlx::query("UPDATE property_types SET schema='<unverified-fixture-schema/>' WHERE code='OM_FIXTURE_XML'").execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE sample_types SET inherit_properties=true,generated_code_prefix='unverified%' WHERE code='OM_FIXTURE_RECORD'").execute(&mut *tx).await.unwrap();
    let changed = required_behaviors_in(&mut tx).await.unwrap();
    assert!(changed.iter().any(|b| b.starts_with("property-transform:")));
    assert!(changed.contains("native.inherit-properties"));
    assert!(changed.contains("native.codegen.unverified-prefix"));
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(required_behaviors_in(&mut tx).await.unwrap(), before);
    tx.rollback().await.unwrap();
}
