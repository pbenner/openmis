//! Secret storage is injected per native instance. These types are never IPC DTOs.
use crate::{
    Error,
    profiles::{Profile, identifier},
};
use openmis_contracts::{dto, values::Presence};
use zeroize::Zeroizing;
mod os;
pub use os::OsSecretStore;

#[derive(Clone)]
pub struct CredentialKey {
    account: String,
}
impl CredentialKey {
    pub fn new(instance: &str, profile: &Profile) -> Result<Self, Error> {
        if !identifier(instance) {
            return Err(Error::Configuration);
        }
        // JSON framing avoids collisions without treating labels as a secret or
        // relying on mutable process-global keyring defaults.
        let account = serde_json::to_string(&(instance, profile.id(), profile.api_base()))
            .map_err(|_| Error::Configuration)?;
        Ok(Self { account })
    }
    pub fn account(&self) -> &str {
        &self.account
    }
}
pub trait SecretStore: Send + Sync {
    fn read(&self, key: &CredentialKey) -> Result<Option<String>, Error>;
    fn write(&self, key: &CredentialKey, secret: &str) -> Result<(), Error>;
    fn remove(&self, key: &CredentialKey) -> Result<(), Error>;
}
pub struct Vault<S: SecretStore> {
    store: S,
    key: CredentialKey,
    token: Option<Zeroizing<String>>,
    generation: u64,
}
impl<S: SecretStore> std::fmt::Debug for Vault<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("authenticated", &self.token.is_some())
            .finish_non_exhaustive()
    }
}
fn valid(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|b| b.is_ascii_graphic())
}
impl<S: SecretStore> Vault<S> {
    pub fn new(store: S, key: CredentialKey) -> Self {
        Self {
            store,
            key,
            token: None,
            generation: 0,
        }
    }
    fn invalidate(&mut self) {
        self.token = None;
        self.generation = self
            .generation
            .checked_add(1)
            .expect("session generation exhausted");
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn current(&self, generation: u64) -> bool {
        self.generation == generation
    }
    pub fn restore(&mut self) -> Result<(), Error> {
        self.invalidate();
        if let Some(token) = self.store.read(&self.key)? {
            let token = Zeroizing::new(token);
            if !valid(&token) {
                return Err(Error::CredentialStore);
            }
            self.token = Some(token);
        }
        Ok(())
    }
    pub fn accept(&mut self, mut session: dto::Session) -> Result<dto::Session, Error> {
        // A failed replacement must not restore the superseded session on restart.
        // The OS adapter records local revocation even when the keyring is locked.
        self.clear()?;
        let Presence::Present(token) =
            std::mem::replace(&mut session.access_token, Presence::Missing)
        else {
            return Err(Error::InvalidResponse);
        };
        let token = Zeroizing::new(token);
        if session.mode != dto::SessionMode::Bearer || !session.identity.active || !valid(&token) {
            return Err(Error::InvalidResponse);
        }
        self.store.write(&self.key, &token)?;
        self.token = Some(token);
        Ok(session)
    }
    /// Trusted Rust transport only: never register this as a webview command.
    pub fn authorization(&self) -> Result<Option<String>, Error> {
        Ok(self
            .token
            .as_ref()
            .map(|token| format!("Bearer {}", token.as_str())))
    }
    pub fn clear(&mut self) -> Result<(), Error> {
        self.invalidate();
        self.store.remove(&self.key)
    }
}
