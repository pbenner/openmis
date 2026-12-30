//! Real isolated PostgreSQL tests: missing fixture configuration is a failure.
use openmis_coordination::control::{ControlStore, DatabaseConfig, initialize};
use openmis_domain::catalog::{CatalogError, CatalogRelease};
use serde_json::json;
use sqlx::ConnectOptions;

fn configuration(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Explicit isolated catalog fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
#[path = "../../../tests/support/catalog.rs"]
mod fixture;
use fixture::fixture;
#[tokio::test]
async fn catalog_is_atomic_immutable_idempotent_and_independent_of_native_activation() {
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(
        &configuration("CONTROL_MIGRATION_TEST"),
        runtime.expected_role(),
    )
    .await
    .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation("catalog-store-fixture", json!({"control_only_test":true}))
        .await
        .unwrap();
    let before = store.installation().await.unwrap();
    let (manifest, release, document) = fixture();
    for _ in 0..2 {
        store
            .install_supplied_catalog(&manifest, &[(&release, &document)])
            .await
            .unwrap();
    }
    assert_eq!(
        store.catalog_release(release.id()).await.unwrap().as_ref(),
        Some(&release)
    );
    let first = store.catalog_releases(None, 1).await.unwrap();
    assert_eq!(first.len(), 1);
    let next = store
        .catalog_releases(Some(first[0].id()), 1)
        .await
        .unwrap();
    assert!(next.iter().all(|entry| entry.id() > first[0].id()));
    assert_eq!(
        store.catalog_document(release.id()).await.unwrap(),
        Some(document.clone())
    );
    assert_eq!(
        store
            .catalog_manifest(release.policy_revision())
            .await
            .unwrap(),
        Some(manifest.clone())
    );
    assert_eq!(store.installation().await.unwrap(), before);
    assert!(!release.native_active());
    assert_eq!(
        store
            .install_supplied_catalog(&manifest, &[(&release, "{}")])
            .await,
        Err(CatalogError::Identity)
    );
    let mut changed = manifest.clone();
    changed.authorities[0].revision = "policy-altered".into();
    assert_eq!(
        store
            .install_supplied_catalog(&changed, &[(&release, &document)])
            .await,
        Err(CatalogError::Conflict)
    );
    changed.revision = "new-manifest-must-roll-back".into();
    let bundle = serde_json::from_str(&document).unwrap();
    let altered_release = CatalogRelease::supplied(
        &changed,
        &changed.releases[0],
        &bundle,
        release.content_digest(),
    )
    .unwrap();
    assert_eq!(
        store
            .install_supplied_catalog(&changed, &[(&altered_release, &document)])
            .await,
        Err(CatalogError::Conflict)
    );
    assert_eq!(
        store.catalog_manifest(&changed.revision).await.unwrap(),
        None
    );
    assert!(store.catalog_releases(None, 257).await.is_err());
    // Both runtime privileges and owner-side triggers protect immutable rows.
    for role in ["CONTROL_RUNTIME_TEST", "CONTROL_MIGRATION_TEST"] {
        let options: sqlx::postgres::PgConnectOptions =
            std::env::var(format!("OPENMIS_{role}_URL"))
                .unwrap()
                .parse()
                .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .unwrap();
        for statement in [
            "UPDATE openmis_control.catalog_release SET document='{}'",
            "DELETE FROM openmis_control.catalog_release",
            "UPDATE openmis_control.catalog_manifest SET snapshot='{}'::jsonb",
            "DELETE FROM openmis_control.catalog_manifest",
        ] {
            assert!(
                sqlx::query(statement).execute(&pool).await.is_err(),
                "{role}: {statement}"
            );
        }
        pool.close().await;
    }
    assert_eq!(
        store.catalog_document(release.id()).await.unwrap(),
        Some(document)
    );
    store.close().await;
}
