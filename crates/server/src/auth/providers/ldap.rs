//! LDAP simple bind over verified TLS (LDAPS or StartTLS). DNs come from operator
//! bindings, not string interpolation of submitted usernames. Native groups own access.
use super::{ProviderError, loopback};
use ldap3::{LdapConnAsync, LdapConnSettings};
use std::{sync::Arc, time::Duration};

pub struct LdapProvider {
    endpoint: String,
    start_tls: bool,
    timeout: Duration,
    tls: Arc<rustls::ClientConfig>,
}
impl LdapProvider {
    pub fn new(
        endpoint: String,
        start_tls: bool,
        timeout_seconds: u64,
        allow_loopback_plaintext: bool,
    ) -> Result<Self, ProviderError> {
        let url = url::Url::parse(&endpoint).map_err(|_| ProviderError::Configuration)?;
        if !(1..=60).contains(&timeout_seconds)
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || !matches!(url.scheme(), "ldap" | "ldaps")
            || (url.scheme() == "ldap"
                && !start_tls
                && !(allow_loopback_plaintext && loopback(&url)))
            || (url.scheme() == "ldaps" && start_tls)
        {
            return Err(ProviderError::Configuration);
        }
        let mut roots = rustls::RootCertStore::empty();
        let certificates = rustls_native_certs::load_native_certs();
        roots.add_parsable_certificates(certificates.certs);
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| ProviderError::Configuration)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Ok(Self {
            endpoint,
            start_tls,
            timeout: Duration::from_secs(timeout_seconds),
            tls: Arc::new(tls),
        })
    }
    pub async fn authenticate(
        &self,
        configured_dn: &str,
        password: &str,
    ) -> Result<String, ProviderError> {
        if configured_dn.is_empty()
            || password.is_empty()
            || configured_dn.len() > 8192
            || password.len() > 65536
        {
            return Err(ProviderError::Rejected);
        }
        tokio::time::timeout(self.timeout, async {
            let settings = LdapConnSettings::new()
                .set_starttls(self.start_tls)
                .set_config(Arc::clone(&self.tls))
                .set_conn_timeout(self.timeout);
            let (connection, mut ldap) = LdapConnAsync::with_settings(settings, &self.endpoint)
                .await
                .map_err(|_| ProviderError::Unavailable)?;
            let driver = tokio::spawn(async move { connection.drive().await });
            // Aborting a request must also close its connection driver, including a
            // timeout while the provider is not responding.
            struct Driver(tokio::task::JoinHandle<Result<(), ldap3::LdapError>>);
            impl Drop for Driver {
                fn drop(&mut self) {
                    self.0.abort();
                }
            }
            let _driver = Driver(driver);
            let result = ldap
                .simple_bind(configured_dn, password)
                .await
                .map_err(|_| ProviderError::Unavailable)?
                .success()
                .map_err(|_| ProviderError::Rejected);
            let _ = ldap.unbind().await;
            result?;
            Ok(configured_dn.to_owned())
        })
        .await
        .map_err(|_| ProviderError::Unavailable)?
    }
}
