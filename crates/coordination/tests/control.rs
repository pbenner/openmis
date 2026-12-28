//! Requires isolated databases and explicit credentials. Missing services fail.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    installation::{ActiveFamily, WriteMode},
};
use serde_json::json;

fn configuration(prefix: &str) -> DatabaseConfig {
    DatabaseConfig::new(
        std::env::var(format!("OPENMIS_{prefix}_URL")).expect("Missing isolated control test URL"),
        std::env::var(format!("OPENMIS_{prefix}_DATABASE")).expect("Missing expected database"),
        std::env::var(format!("OPENMIS_{prefix}_ROLE")).expect("Missing expected principal"),
        2,
    )
    .unwrap()
}

#[tokio::test]
async fn control_initialization_is_separate_idempotent_and_write_disabled() {
    let migration = configuration("CONTROL_MIGRATION_TEST");
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    let manifest = json!({"release":"7.0.0", "release_bundle_sha256":"7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c"});
    let first = store
        .register_installation("fixture-installation", manifest.clone())
        .await
        .unwrap();
    assert_eq!(first.active_family, ActiveFamily::Openbis);
    assert_eq!(first.mode, WriteMode::ReadOnly);
    assert_eq!(first.epoch, 0);
    assert_eq!(
        store
            .register_installation("fixture-installation", manifest)
            .await
            .unwrap(),
        first
    );
    assert!(
        store
            .register_installation("different-installation", json!({}))
            .await
            .is_err()
    );
    let loaded = store.installation().await.unwrap().unwrap();
    assert_eq!(loaded, first);
    store.close().await;
}

#[tokio::test]
async fn legacy_and_nonempty_databases_are_rejected_without_control_objects() {
    for prefix in ["LEGACY_REJECTION_TEST", "NONEMPTY_REJECTION_TEST"] {
        let config = configuration(prefix);
        assert!(initialize(&config, "fixture_runtime").await.is_err());
        assert!(ControlStore::connect(config).await.is_err());
    }
}

#[test]
fn invalid_connection_settings_do_not_echo_passwords() {
    assert!(
        DatabaseConfig::new(
            "postgresql:///control".into(),
            "control".into(),
            "runtime".into(),
            1
        )
        .is_err()
    );
    let result = DatabaseConfig::new(
        "broken-password-secret".into(),
        "control".into(),
        "runtime".into(),
        1,
    );
    let message = result.unwrap_err().to_string();
    assert!(!message.contains("password-secret"));
    let value = DatabaseConfig::new(
        "postgresql://runtime:password-secret@127.0.0.1/control".into(),
        "control".into(),
        "runtime".into(),
        1,
    )
    .unwrap();
    assert!(!format!("{value:?}").contains("password-secret"));
}
