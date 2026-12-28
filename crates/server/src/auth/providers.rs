//! Established provider clients with explicit identity bindings. An authenticated
//! provider subject never creates a native user or grants permissions implicitly.
use openmis_domain::authorization::Identity;
use serde::{Deserialize, Serialize};

pub mod ldap;
pub mod oidc;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityBinding {
    pub provider_id: String,
    pub subject: String,
    pub native_user_name: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingError {
    Unmapped,
    Ambiguous,
    Inactive,
}

pub fn map_identity(
    provider: &str,
    subject: &str,
    bindings: &[IdentityBinding],
    identities: &[Identity],
    now: i64,
) -> Result<Identity, MappingError> {
    let matches: Vec<_> = bindings
        .iter()
        .filter(|binding| binding.provider_id == provider && binding.subject == subject)
        .collect();
    let binding = match matches.as_slice() {
        [] => return Err(MappingError::Unmapped),
        [one] => one,
        _ => return Err(MappingError::Ambiguous),
    };
    let matches: Vec<_> = identities
        .iter()
        .filter(|identity| identity.user_name == binding.native_user_name)
        .collect();
    let identity = match matches.as_slice() {
        [] => return Err(MappingError::Unmapped),
        [one] => one,
        _ => return Err(MappingError::Ambiguous),
    };
    if !identity.valid_at(now) {
        return Err(MappingError::Inactive);
    }
    Ok((*identity).clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    Configuration,
    Unavailable,
    Rejected,
    UnsupportedMode,
}
impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Authentication provider: {self:?}")
    }
}
impl std::error::Error for ProviderError {}

pub(super) fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        // URL's non-special LDAP scheme represents numeric IPv4 hosts as domains.
        Some(url::Host::Domain(host)) => host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback()),
        _ => false,
    }
}
