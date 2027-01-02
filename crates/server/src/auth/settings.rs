//! Explicit operator-selected authentication file, parsed by the central configuration
//! loader. It contains provider settings and subject bindings, never passwords.
use super::providers::{IdentityBinding, ProviderError, ldap::LdapProvider, oidc::OidcProvider};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

fn timeout() -> u64 {
    10
}
fn session_capacity() -> u32 {
    100_000
}
fn identity_capacity() -> u32 {
    32
}
fn challenge_capacity() -> u32 {
    1024
}
fn lifetime() -> u64 {
    28_800
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    origin: String,
    #[serde(default = "lifetime")]
    session_ttl_seconds: u64,
    #[serde(default = "session_capacity")]
    max_sessions: u32,
    #[serde(default = "identity_capacity")]
    max_sessions_per_identity: u32,
    #[serde(default = "challenge_capacity")]
    max_pending_challenges: u32,
    project_authorization: Option<bool>,
    project_authorization_users: Option<String>,
    providers: Vec<RawProvider>,
    #[serde(default)]
    bindings: Vec<IdentityBinding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvider {
    id: String,
    label: String,
    kind: String,
    endpoint: String,
    client_id: Option<String>,
    client_secret_env: Option<String>,
    redirect_uri: Option<String>,
    start_tls: Option<bool>,
    #[serde(default = "timeout")]
    timeout_seconds: u64,
    #[serde(default)]
    allow_loopback_plaintext: bool,
}

#[derive(Clone)]
pub struct ProviderDefinition {
    pub id: String,
    pub label: String,
    kind: String,
    endpoint: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    redirect_uri: Option<String>,
    start_tls: bool,
    timeout_seconds: u64,
    allow_loopback_plaintext: bool,
}
impl std::fmt::Debug for ProviderDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderDefinition")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub origin: String,
    pub session_ttl_seconds: u64,
    pub limits: openmis_coordination::sessions::AuthLimits,
    pub project_authorization: bool,
    pub providers: Vec<ProviderDefinition>,
    pub bindings: Vec<IdentityBinding>,
    pub secret_sources: Vec<String>,
}
impl AuthConfig {
    pub fn load(
        path: &Path,
        environment: &BTreeMap<String, String>,
        resolve_secrets: bool,
    ) -> Result<Self, ProviderError> {
        Self::read(path, environment, resolve_secrets, false)
    }
    pub fn standalone(
        path: &Path,
        environment: &BTreeMap<String, String>,
        resolve: bool,
    ) -> Result<Self, ProviderError> {
        Self::read(path, environment, resolve, true)
    }
    fn read(
        path: &Path,
        environment: &BTreeMap<String, String>,
        resolve_secrets: bool,
        standalone: bool,
    ) -> Result<Self, ProviderError> {
        let file = fs::File::open(path).map_err(|_| ProviderError::Configuration)?;
        let mut text = String::new();
        file.take(1_048_577)
            .read_to_string(&mut text)
            .map_err(|_| ProviderError::Configuration)?;
        if text.len() > 1_048_576 {
            return Err(ProviderError::Configuration);
        }
        let raw: FileConfig = toml::from_str(&text).map_err(|_| ProviderError::Configuration)?;
        let limits = openmis_coordination::sessions::AuthLimits {
            max_sessions: raw.max_sessions,
            max_sessions_per_identity: raw.max_sessions_per_identity,
            max_challenges: raw.max_pending_challenges,
        };
        if !limits.valid() {
            return Err(ProviderError::Configuration);
        }
        let origin = url::Url::parse(&raw.origin).map_err(|_| ProviderError::Configuration)?;
        if origin.origin().ascii_serialization() != raw.origin
            || origin.scheme() != "https"
            || !(60..=86_400).contains(&raw.session_ttl_seconds)
            || raw.providers.is_empty()
            || raw.providers.len() > 32
            || raw.bindings.len() > 100_000
            || if standalone {
                raw.project_authorization.is_some()
                    || raw.project_authorization_users.is_some()
                    || !raw.bindings.is_empty()
            } else {
                raw.project_authorization.is_none()
                    || raw.project_authorization_users.as_deref() != Some(".*")
            }
        {
            return Err(ProviderError::Configuration);
        }
        let mut providers = Vec::new();
        let mut ids = BTreeSet::new();
        let mut secret_sources = Vec::new();
        for provider in raw.providers {
            if provider.id.is_empty()
                || provider.id.len() > 128
                || !provider
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                || !ids.insert(provider.id.clone())
                || provider.label.is_empty()
                || !(1..=60).contains(&provider.timeout_seconds)
            {
                return Err(ProviderError::Configuration);
            }
            let endpoint =
                url::Url::parse(&provider.endpoint).map_err(|_| ProviderError::Configuration)?;
            if !endpoint.username().is_empty()
                || endpoint.password().is_some()
                || endpoint.host().is_none()
            {
                return Err(ProviderError::Configuration);
            }
            match provider.kind.as_str() {
                "oidc" => {
                    if provider.client_id.as_ref().is_none_or(String::is_empty)
                        || provider.start_tls.is_some()
                        || !(endpoint.scheme() == "https"
                            || (provider.allow_loopback_plaintext
                                && endpoint.scheme() == "http"
                                && super::providers::loopback(&endpoint)))
                    {
                        return Err(ProviderError::Configuration);
                    }
                    let redirect = url::Url::parse(
                        provider
                            .redirect_uri
                            .as_deref()
                            .ok_or(ProviderError::Configuration)?,
                    )
                    .map_err(|_| ProviderError::Configuration)?;
                    if redirect.origin() != origin.origin()
                        || redirect.fragment().is_some()
                        || !redirect.username().is_empty()
                        || redirect.password().is_some()
                    {
                        return Err(ProviderError::Configuration);
                    }
                }
                "ldap" => {
                    if provider.client_id.is_some()
                        || provider.client_secret_env.is_some()
                        || provider.redirect_uri.is_some()
                    {
                        return Err(ProviderError::Configuration);
                    }
                    LdapProvider::new(
                        provider.endpoint.clone(),
                        provider.start_tls.unwrap_or(false),
                        provider.timeout_seconds,
                        provider.allow_loopback_plaintext,
                    )?;
                }
                _ => return Err(ProviderError::UnsupportedMode),
            }
            let secret = provider
                .client_secret_env
                .map(|name| {
                    if name.is_empty()
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    {
                        return Err(ProviderError::Configuration);
                    }
                    secret_sources.push(name.clone());
                    if resolve_secrets {
                        Ok(Some(
                            environment
                                .get(&name)
                                .filter(|v| !v.is_empty())
                                .ok_or(ProviderError::Configuration)?
                                .clone(),
                        ))
                    } else {
                        Ok(None)
                    }
                })
                .transpose()?
                .flatten();
            providers.push(ProviderDefinition {
                id: provider.id,
                label: provider.label,
                kind: provider.kind,
                endpoint: provider.endpoint,
                client_id: provider.client_id,
                client_secret: secret,
                redirect_uri: provider.redirect_uri,
                start_tls: provider.start_tls.unwrap_or(false),
                timeout_seconds: provider.timeout_seconds,
                allow_loopback_plaintext: provider.allow_loopback_plaintext,
            });
        }
        let mut bindings = BTreeSet::new();
        for binding in &raw.bindings {
            if !ids.contains(&binding.provider_id)
                || binding.subject.len() > 4096
                || binding.native_user_name.len() > 512
                || binding.subject.is_empty()
                || binding.native_user_name.is_empty()
                || !bindings.insert((&binding.provider_id, &binding.subject))
            {
                return Err(ProviderError::Configuration);
            }
        }
        Ok(Self {
            limits,
            origin: raw.origin,
            session_ttl_seconds: raw.session_ttl_seconds,
            project_authorization: raw.project_authorization.unwrap_or(false),
            providers,
            bindings: raw.bindings,
            secret_sources,
        })
    }
}
pub enum Provider {
    Oidc(Box<OidcProvider>),
    Ldap(LdapProvider),
}
pub struct ProviderRegistry {
    pub config: AuthConfig,
    pub providers: BTreeMap<String, Provider>,
}
impl ProviderRegistry {
    pub async fn connect(config: AuthConfig) -> Result<Self, ProviderError> {
        let mut providers = BTreeMap::new();
        for definition in &config.providers {
            let provider = match definition.kind.as_str() {
                "oidc" => Provider::Oidc(Box::new(
                    OidcProvider::discover(
                        definition.endpoint.clone(),
                        definition
                            .client_id
                            .clone()
                            .ok_or(ProviderError::Configuration)?,
                        definition.client_secret.clone(),
                        definition
                            .redirect_uri
                            .clone()
                            .ok_or(ProviderError::Configuration)?,
                        definition.timeout_seconds,
                        definition.allow_loopback_plaintext,
                    )
                    .await?,
                )),
                "ldap" => Provider::Ldap(LdapProvider::new(
                    definition.endpoint.clone(),
                    definition.start_tls,
                    definition.timeout_seconds,
                    definition.allow_loopback_plaintext,
                )?),
                _ => return Err(ProviderError::UnsupportedMode),
            };
            providers.insert(definition.id.clone(), provider);
        }
        Ok(Self { config, providers })
    }
    /// Called only after the configured provider validates credentials. Native
    /// identity matching is explicit and exact; failed mappings reveal no user data.
    pub async fn resolve_subject(
        &self,
        directory: &super::Directory,
        provider_id: &str,
        subject: &str,
        now: i64,
    ) -> Result<openmis_compatibility::openbis_7_0::access::NativeIdentity, ProviderError> {
        if !self.providers.contains_key(provider_id) {
            return Err(ProviderError::Rejected);
        }
        let directory = match directory {
            super::Directory::Native(d) => d,
            super::Directory::Standalone(pool) => {
                let identity =
                    openmis_compatibility::standalone::access::resolve(pool, provider_id, subject)
                        .await
                        .map_err(|_| ProviderError::Unavailable)?
                        .ok_or(ProviderError::Rejected)?;
                return Ok(openmis_compatibility::openbis_7_0::access::NativeIdentity {
                    display_name: identity.user_name.clone(),
                    revision: identity.id.clone(),
                    email: None,
                    identity,
                });
            }
        };
        let binding = self
            .config
            .bindings
            .iter()
            .find(|binding| binding.provider_id == provider_id && binding.subject == subject)
            .ok_or(ProviderError::Rejected)?;
        let native = directory
            .by_name(&binding.native_user_name)
            .await
            .map_err(|_| ProviderError::Unavailable)?
            .ok_or(ProviderError::Rejected)?;
        super::providers::map_identity(
            provider_id,
            subject,
            &self.config.bindings,
            std::slice::from_ref(&native.identity),
            now,
        )
        .map_err(|_| ProviderError::Rejected)?;
        Ok(native)
    }
    pub async fn credentials(
        &self,
        directory: &super::Directory,
        provider_id: &str,
        native_user_name: &str,
        password: &str,
        now: i64,
    ) -> Result<openmis_compatibility::openbis_7_0::access::NativeIdentity, ProviderError> {
        let Some(Provider::Ldap(provider)) = self.providers.get(provider_id) else {
            return Err(ProviderError::UnsupportedMode);
        };
        if matches!(directory, super::Directory::Standalone(_)) {
            let subject = provider.authenticate(native_user_name, password).await?;
            return self
                .resolve_subject(directory, provider_id, &subject, now)
                .await;
        }
        let bindings: Vec<_> = self
            .config
            .bindings
            .iter()
            .filter(|binding| {
                binding.provider_id == provider_id && binding.native_user_name == native_user_name
            })
            .collect();
        let [binding] = bindings.as_slice() else {
            return Err(ProviderError::Rejected);
        };
        let subject = provider.authenticate(&binding.subject, password).await?;
        self.resolve_subject(directory, provider_id, &subject, now)
            .await
    }
}
