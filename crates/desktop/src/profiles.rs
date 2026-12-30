//! Profile identity and directory validation are pure and instance-scoped.
use crate::Error;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use url::Url;
mod store;
pub use store::{Preferences, ProfileStore};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "ProfileInput")]
pub struct Profile {
    id: String,
    label: String,
    api_base: String,
    allow_loopback_http: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    login_callback: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileInput {
    id: String,
    label: String,
    api_base: String,
    allow_loopback_http: bool,
    #[serde(default)]
    login_callback: Option<String>,
}
impl TryFrom<ProfileInput> for Profile {
    type Error = Error;
    fn try_from(v: ProfileInput) -> Result<Self, Error> {
        Self::new(&v.id, &v.label, &v.api_base, v.allow_loopback_http)?
            .with_login_callback(v.login_callback)
    }
}
pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
impl Profile {
    pub fn new(
        id: &str,
        label: &str,
        endpoint: &str,
        allow_loopback_http: bool,
    ) -> Result<Self, Error> {
        if !identifier(id)
            || label.trim().is_empty()
            || label.len() > 256
            || label.chars().any(char::is_control)
            || endpoint.len() > 2048
            || endpoint.contains(['\\', '\r', '\n', '\t'])
        {
            return Err(Error::Configuration);
        }
        let url = Url::parse(endpoint).map_err(|_| Error::Configuration)?;
        let loopback = match url.host() {
            Some(url::Host::Domain("localhost")) => true,
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if !(url.scheme() == "https" || (allow_loopback_http && url.scheme() == "http" && loopback))
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.path().ends_with("/api/v1/")
            || endpoint != url.as_str()
        {
            return Err(Error::Configuration);
        }
        Ok(Self {
            id: id.into(),
            label: label.into(),
            api_base: url.into(),
            allow_loopback_http,
            login_callback: None,
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn api_base(&self) -> &str {
        &self.api_base
    }
    pub fn allow_loopback_http(&self) -> bool {
        self.allow_loopback_http
    }
    pub fn with_login_callback(mut self, callback: Option<String>) -> Result<Self, Error> {
        if let Some(value) = &callback {
            crate::login::callback::CallbackEndpoint::parse(value)?;
        }
        self.login_callback = callback;
        Ok(self)
    }
    pub fn login_callback(&self) -> Option<&str> {
        self.login_callback.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct Directories {
    preferences: PathBuf,
    cache: PathBuf,
}
impl Directories {
    pub fn new(preferences: PathBuf, cache: PathBuf) -> Result<Self, Error> {
        for path in [&preferences, &cache] {
            if !path.is_absolute()
                || path
                    .components()
                    .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            {
                return Err(Error::Configuration);
            }
        }
        if preferences.starts_with(&cache) || cache.starts_with(&preferences) {
            return Err(Error::Configuration);
        }
        Ok(Self { preferences, cache })
    }
    pub fn preferences(&self) -> &Path {
        &self.preferences
    }
    pub fn cache(&self) -> &Path {
        &self.cache
    }
}
