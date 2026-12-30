//! Operator-owned repository policies. A candidate never chooses its reviewers.
use super::verifier::ReviewError;
use openmis_domain::{catalog::CatalogRelease, proposal::Proposal};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewMode {
    Production,
    Fixture,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewAuthority {
    pub id: String,
    pub repository: String,
    pub revision: String,
    pub api_base: String,
    pub repository_id: u64,
    pub manifest_path: String,
    pub bundle_path: String,
    pub require_merge: bool,
    pub freshness_seconds: u32,
    pub timeout_seconds: u32,
    pub fixture_only: bool,
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control())
}
fn relative(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 1024
        && !s.contains(['\\', '\0', '?', '#', '%'])
        && s.split('/').count() <= 32
        && s.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}
pub(super) fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        && !matches!(s, "." | "..")
}
fn endpoint(text: &str, mode: ReviewMode) -> Result<Url, ReviewError> {
    let value = Url::parse(text).map_err(|_| ReviewError::Configuration)?;
    let loopback = match value.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if value.host().is_none()
        || value.query().is_some()
        || value.fragment().is_some()
        || !value.username().is_empty()
        || value.password().is_some()
        || !(value.scheme() == "https"
            || mode == ReviewMode::Fixture && value.scheme() == "http" && loopback)
    {
        return Err(ReviewError::Configuration);
    }
    Ok(value)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewReference {
    pub pull: u64,
    pub review: u64,
}
impl ReviewAuthority {
    pub fn repository_parts(&self) -> Result<(&str, &str), ReviewError> {
        let prefix = self
            .repository
            .find("://")
            .ok_or(ReviewError::Configuration)?
            + 3;
        let path = self.repository[prefix..]
            .split_once('/')
            .ok_or(ReviewError::Configuration)?
            .1;
        let (owner, repo) = path.split_once('/').ok_or(ReviewError::Configuration)?;
        if !slug(owner) || !slug(repo) {
            return Err(ReviewError::Configuration);
        }
        Ok((owner, repo))
    }
    pub fn review_reference(&self, text: &str) -> Result<ReviewReference, ReviewError> {
        let reference = Url::parse(text).map_err(|_| ReviewError::Invalid)?;
        let source = Url::parse(&self.repository).map_err(|_| ReviewError::Configuration)?;
        if reference.origin() != source.origin()
            || reference.query().is_some()
            || !reference.username().is_empty()
            || reference.password().is_some()
        {
            return Err(ReviewError::Rejected);
        }
        let path = reference
            .path()
            .strip_prefix(&format!("{}/pull/", source.path()))
            .ok_or(ReviewError::Rejected)?;
        let pull = path.parse::<u64>().map_err(|_| ReviewError::Rejected)?;
        let review = reference
            .fragment()
            .and_then(|f| f.strip_prefix("pullrequestreview-"))
            .ok_or(ReviewError::Rejected)?
            .parse::<u64>()
            .map_err(|_| ReviewError::Rejected)?;
        if pull == 0
            || review == 0
            || path != pull.to_string()
            || reference.fragment() != Some(&format!("pullrequestreview-{review}"))
        {
            return Err(ReviewError::Rejected);
        }
        Ok(ReviewReference { pull, review })
    }
}
#[derive(Clone)]
pub struct AuthorityRegistry {
    policies: BTreeMap<String, ReviewAuthority>,
    mode: ReviewMode,
}
impl AuthorityRegistry {
    /// Decode operator-supplied configuration; the application supplies its path
    /// and credentials separately. There is no implicit repository or API URL.
    pub fn from_json(document: &[u8], mode: ReviewMode) -> Result<Self, ReviewError> {
        if document.len() > 1024 * 1024 {
            return Err(ReviewError::Capacity);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Configuration {
            authorities: Vec<ReviewAuthority>,
        }
        let config: Configuration =
            serde_json::from_slice(document).map_err(|_| ReviewError::Configuration)?;
        Self::new(config.authorities, mode)
    }
    pub fn new(policies: Vec<ReviewAuthority>, mode: ReviewMode) -> Result<Self, ReviewError> {
        if policies.is_empty() || policies.len() > 256 {
            return Err(ReviewError::Configuration);
        }
        let mut entries = BTreeMap::new();
        for policy in policies {
            if !identifier(&policy.id)
                || !identifier(&policy.revision)
                || policy.repository_id == 0
                || !(1..=3600).contains(&policy.freshness_seconds)
                || !(1..=60).contains(&policy.timeout_seconds)
                || !relative(&policy.manifest_path)
                || !relative(&policy.bundle_path)
                || policy.manifest_path == policy.bundle_path
                || policy.fixture_only && mode == ReviewMode::Production
            {
                return Err(ReviewError::Configuration);
            }
            let repository = endpoint(&policy.repository, mode)?;
            let api = endpoint(&policy.api_base, mode)?;
            // These are GitHub protocol trust boundaries, not fallback endpoints.
            // A local operator cannot redirect a public source's reviews to an
            // unrelated service that asserts the same numeric repository ID.
            if !policy.fixture_only {
                let trusted = if repository.host_str() == Some("github.com") {
                    repository.port_or_known_default() == Some(443)
                        && api.scheme() == "https"
                        && api.host_str() == Some("api.github.com")
                        && api.port_or_known_default() == Some(443)
                        && api.path() == "/"
                } else {
                    api.origin() == repository.origin() && api.path() == "/api/v3/"
                };
                if !trusted {
                    return Err(ReviewError::Configuration);
                }
            }
            policy.repository_parts()?;
            if entries.insert(policy.id.clone(), policy).is_some() {
                return Err(ReviewError::Configuration);
            }
        }
        Ok(Self {
            policies: entries,
            mode,
        })
    }
    pub fn policies(&self) -> impl Iterator<Item = &ReviewAuthority> {
        self.policies.values()
    }
    pub fn mode(&self) -> ReviewMode {
        self.mode
    }
    pub fn policy(&self, id: &str) -> Option<&ReviewAuthority> {
        self.policies.get(id)
    }
    pub(super) fn check(
        &self,
        proposal: &Proposal,
        bindings: &AuthorityBindings,
    ) -> Result<(), ReviewError> {
        if proposal.lineage.authority_ids.is_empty()
            || proposal.lineage.authority_ids.len() > 256
            || proposal
                .lineage
                .authority_ids
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                != proposal.lineage.authority_ids.len()
        {
            return Err(ReviewError::Rejected);
        }
        for id in &proposal.lineage.authority_ids {
            let policy = self.policy(id).ok_or(ReviewError::Unavailable)?;
            if bindings.repositories.get(id) != Some(&policy.repository) {
                return Err(ReviewError::Rejected);
            }
        }
        Ok(())
    }
}
pub struct AuthorityBindings {
    repositories: BTreeMap<String, String>,
}
impl AuthorityBindings {
    pub fn from_releases(releases: &[CatalogRelease]) -> Result<Self, ReviewError> {
        if releases.is_empty() || releases.len() > 512 {
            return Err(ReviewError::Capacity);
        }
        let mut repositories = BTreeMap::new();
        for release in releases {
            for (id, repository) in release.authority_repositories() {
                if repositories
                    .insert(id, repository.clone())
                    .is_some_and(|old| old != repository)
                {
                    return Err(ReviewError::Rejected);
                }
            }
        }
        Ok(Self { repositories })
    }
}
