//! Requires an isolated session bus and synthetic GNOME Keyring collection.
//! Missing prerequisites fail; this target is excluded from ordinary unit runs.
use keyring_core::api::CredentialStoreApi;
use openmis_desktop::{
    credentials::{CredentialKey, OsSecretStore, SecretStore},
    profiles::Profile,
};
use std::{path::PathBuf, process::Command};

fn fixture() -> PathBuf {
    let root = PathBuf::from(
        std::env::var_os("OPENMIS_SECRET_SERVICE_FIXTURE")
            .expect("Explicit isolated credential fixture is required"),
    );
    assert!(root.is_absolute() && root.join("fixture-owned").is_file());
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("Isolated session bus is required");
    let path = bus
        .strip_prefix("unix:path=")
        .expect("Fixture uses an explicit private Unix socket")
        .split(',')
        .next()
        .unwrap();
    let decoded = url::Url::parse(&format!("file://{path}"))
        .unwrap()
        .to_file_path()
        .unwrap();
    assert!(
        decoded.starts_with(&root),
        "Never test against a user's session bus"
    );
    root
}
fn key(instance: &str) -> CredentialKey {
    CredentialKey::new(
        instance,
        &Profile::new(
            "research",
            "Research",
            "https://research.example/api/v1/",
            false,
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn actual_secret_service_persists_rotates_and_removes_only_the_selected_credential() {
    let root = fixture();
    let instance = uuid::Uuid::new_v4().to_string();
    let key = key(&instance);
    let first = OsSecretStore::new(root.join("roundtrip-revocations")).unwrap();
    first.write(&key, "fixture-first-token").unwrap();
    let restarted = OsSecretStore::new(root.join("roundtrip-revocations")).unwrap();
    assert_eq!(
        restarted.read(&key).unwrap().as_deref(),
        Some("fixture-first-token")
    );
    restarted.write(&key, "fixture-rotated-token").unwrap();
    assert_eq!(
        first.read(&key).unwrap().as_deref(),
        Some("fixture-rotated-token")
    );
    let independent = zbus_secret_service_keyring_store::Store::new().unwrap();
    let entry = independent
        .build("org.openmis.desktop.session", key.account(), None)
        .unwrap();
    assert_eq!(entry.get_password().unwrap(), "fixture-rotated-token");
    restarted.remove(&key).unwrap();
    assert!(first.read(&key).unwrap().is_none());
    assert!(matches!(
        entry.get_password(),
        Err(keyring_core::Error::NoEntry)
    ));
}

#[test]
fn unavailable_store_cannot_resurrect_a_locally_revoked_session_after_restart() {
    let root = fixture();
    let instance = std::env::var("OPENMIS_SECRET_FIXTURE_INSTANCE")
        .unwrap_or_else(|_| uuid::Uuid::new_v4().to_string());
    let key = key(&instance);
    let store = OsSecretStore::new(root.join("failure-revocations")).unwrap();
    if std::env::var("OPENMIS_SECRET_FIXTURE_MODE").as_deref() == Ok("unavailable") {
        assert!(store.remove(&key).is_err());
        assert!(store.read(&key).unwrap().is_none());
        return;
    }
    store.write(&key, "fixture-surviving-secret").unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unavailable_store_cannot_resurrect_a_locally_revoked_session_after_restart",
        ])
        .env("OPENMIS_SECRET_FIXTURE_MODE", "unavailable")
        .env("OPENMIS_SECRET_FIXTURE_INSTANCE", &instance)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!(
                "unix:path={}",
                url::Url::from_file_path(root.join("unavailable-bus"))
                    .unwrap()
                    .path()
            ),
        )
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "Isolated unavailable-store child failed"
    );
    let restarted = OsSecretStore::new(root.join("failure-revocations")).unwrap();
    assert!(restarted.read(&key).unwrap().is_none());
    let independent = zbus_secret_service_keyring_store::Store::new().unwrap();
    let entry = independent
        .build("org.openmis.desktop.session", key.account(), None)
        .unwrap();
    assert_eq!(entry.get_password().unwrap(), "fixture-surviving-secret");
    restarted.write(&key, "fixture-new-login").unwrap();
    assert_eq!(
        restarted.read(&key).unwrap().as_deref(),
        Some("fixture-new-login")
    );
    restarted.remove(&key).unwrap();
    assert!(matches!(
        entry.get_password(),
        Err(keyring_core::Error::NoEntry)
    ));
}
