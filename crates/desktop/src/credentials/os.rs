//! Explicit Secret Service backend; no process-global keyring selection and no
//! plaintext fallback when the Linux login collection is locked/unavailable.
use super::{CredentialKey, SecretStore};
use crate::Error;
use keyring_core::api::CredentialStoreApi;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zbus_secret_service_keyring_store::Store;

const SERVICE: &str = "org.openmis.desktop.session";
pub struct OsSecretStore {
    store: Mutex<Option<Arc<Store>>>,
    revocations: PathBuf,
}
impl OsSecretStore {
    pub fn new(revocations: PathBuf) -> Result<Self, Error> {
        if !revocations.is_absolute() {
            return Err(Error::Configuration);
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&revocations)
            .map_err(|_| Error::CredentialStore)?;
        if !fs::symlink_metadata(&revocations)
            .map_err(|_| Error::CredentialStore)?
            .is_dir()
        {
            return Err(Error::CredentialStore);
        }
        Ok(Self {
            store: Mutex::new(None),
            revocations,
        })
    }
    fn marker(&self, key: &CredentialKey) -> PathBuf {
        self.revocations.join(format!(
            "{:x}.revoked",
            Sha256::digest(key.account().as_bytes())
        ))
    }
    fn revoked(&self, key: &CredentialKey) -> Result<bool, Error> {
        match fs::symlink_metadata(self.marker(key)) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(Error::CredentialStore),
        }
    }
    fn mark_revoked(&self, key: &CredentialKey) -> Result<(), Error> {
        let mut marker = tempfile::NamedTempFile::new_in(&self.revocations)
            .map_err(|_| Error::CredentialStore)?;
        marker
            .write_all(b"OpenMIS local session revoked\n")
            .map_err(|_| Error::CredentialStore)?;
        marker
            .as_file()
            .sync_all()
            .map_err(|_| Error::CredentialStore)?;
        marker
            .persist(self.marker(key))
            .map_err(|_| Error::CredentialStore)?;
        sync_directory(&self.revocations)
    }
    fn entry(&self, key: &CredentialKey) -> Result<keyring_core::Entry, Error> {
        let mut store = self.store.lock().map_err(|_| Error::CredentialStore)?;
        if store.is_none() {
            *store = Some(Store::new().map_err(|_| Error::CredentialStore)?);
        }
        store
            .as_ref()
            .ok_or(Error::CredentialStore)?
            .build(SERVICE, key.account(), None)
            .map_err(|_| Error::CredentialStore)
    }
}
impl SecretStore for OsSecretStore {
    fn read(&self, key: &CredentialKey) -> Result<Option<String>, Error> {
        if self.revoked(key)? {
            return Ok(None);
        }
        match self.entry(key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(_) => Err(Error::CredentialStore),
        }
    }
    fn write(&self, key: &CredentialKey, secret: &str) -> Result<(), Error> {
        self.entry(key)?
            .set_password(secret)
            .map_err(|_| Error::CredentialStore)?;
        match fs::remove_file(self.marker(key)) {
            Ok(()) => sync_directory(&self.revocations),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Error::CredentialStore),
        }
    }
    fn remove(&self, key: &CredentialKey) -> Result<(), Error> {
        // Keep local logout effective across restarts even if Secret Service is
        // currently locked. The marker contains no credential material.
        self.mark_revoked(key)?;
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(_) => Err(Error::CredentialStore),
        }
    }
}
fn sync_directory(path: &Path) -> Result<(), Error> {
    fs::File::open(path)
        .and_then(|f| f.sync_all())
        .map_err(|_| Error::CredentialStore)
}
