use openmis_contracts::{Wire, dto, values::Presence};
use openmis_desktop::{
    Error,
    credentials::{CredentialKey, SecretStore, Vault},
    profiles::Profile,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Default)]
pub(super) struct Store {
    values: Arc<Mutex<BTreeMap<String, String>>>,
    unavailable: Arc<AtomicBool>,
}
impl SecretStore for Store {
    fn read(&self, key: &CredentialKey) -> Result<Option<String>, Error> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(Error::CredentialStore);
        }
        Ok(self.values.lock().unwrap().get(key.account()).cloned())
    }
    fn write(&self, key: &CredentialKey, secret: &str) -> Result<(), Error> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(Error::CredentialStore);
        }
        self.values
            .lock()
            .unwrap()
            .insert(key.account().into(), secret.into());
        Ok(())
    }
    fn remove(&self, key: &CredentialKey) -> Result<(), Error> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(Error::CredentialStore);
        }
        self.values.lock().unwrap().remove(key.account());
        Ok(())
    }
}
pub(super) fn key(instance: &str, endpoint: &str) -> CredentialKey {
    CredentialKey::new(
        instance,
        &Profile::new("profile", "Profile", endpoint, false).unwrap(),
    )
    .unwrap()
}
pub(super) fn session(token: &str) -> dto::Session {
    dto::Session::from_json(&serde_json::json!({"id":"session", "identity":{"id":"actor","revision":"1","user_name":"researcher","display_name":"Researcher","active":true},"expires_at":"2030-01-01T00:00:00Z","mode":"bearer","access_token":token}).to_string()).unwrap()
}

#[test]
fn token_is_stored_in_injected_store_and_stripped_from_the_ui_result() {
    let store = Store::default();
    let key = key("instance-a", "https://a.example/api/v1/");
    let mut vault = Vault::new(store.clone(), key.clone());
    let result = vault.accept(session("private-token")).unwrap();
    assert!(matches!(result.access_token, Presence::Missing));
    assert!(!result.to_json().unwrap().contains("private-token"));
    assert_eq!(store.read(&key).unwrap().as_deref(), Some("private-token"));
    assert_eq!(
        vault.authorization().unwrap().as_deref(),
        Some("Bearer private-token")
    );
    assert!(!format!("{vault:?}").contains("private-token"));
}

#[test]
fn credentials_are_bound_to_instance_profile_and_endpoint() {
    let store = Store::default();
    let a = key("instance-a", "https://a.example/api/v1/");
    let b = key("instance-b", "https://a.example/api/v1/");
    let c = key("instance-a", "https://b.example/api/v1/");
    assert_ne!(a.account(), b.account());
    assert_ne!(a.account(), c.account());
    let mut first = Vault::new(store.clone(), a);
    first.accept(session("private-token")).unwrap();
    for key in [b, c] {
        let mut other = Vault::new(store.clone(), key);
        other.restore().unwrap();
        assert!(other.authorization().unwrap().is_none());
    }
}

#[test]
fn rotation_logout_and_store_failure_invalidate_outstanding_replies() {
    let store = Store::default();
    let mut vault = Vault::new(
        store.clone(),
        key("instance-a", "https://a.example/api/v1/"),
    );
    vault.accept(session("first-token")).unwrap();
    let before = vault.generation();
    vault.accept(session("rotated-token")).unwrap();
    assert!(!vault.current(before));
    let before_logout = vault.generation();
    store.unavailable.store(true, Ordering::SeqCst);
    assert!(vault.clear().is_err());
    assert!(!vault.current(before_logout));
    assert!(vault.authorization().unwrap().is_none());
    assert!(vault.accept(session("unpersisted-token")).is_err());
    assert!(vault.authorization().unwrap().is_none());
    store.unavailable.store(false, Ordering::SeqCst);
    vault.clear().unwrap();
    assert!(store.values.lock().unwrap().is_empty());
}

#[test]
fn malformed_or_cookie_sessions_never_become_bearer_credentials() {
    let store = Store::default();
    let mut vault = Vault::new(
        store.clone(),
        key("instance-a", "https://a.example/api/v1/"),
    );
    let mut cookie = session("cookie-token");
    cookie.mode = dto::SessionMode::Cookie;
    assert!(vault.accept(cookie).is_err());
    assert!(vault.accept(session("bad\r\nheader")).is_err());
    let mut inactive = session("inactive-token");
    inactive.identity.active = false;
    assert!(vault.accept(inactive).is_err());
    let mut missing = session("missing-token");
    missing.access_token = Presence::Missing;
    assert!(vault.accept(missing).is_err());
    assert!(store.values.lock().unwrap().is_empty());
}
