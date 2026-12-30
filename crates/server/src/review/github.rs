//! Read-only GitHub source proof. Requests are built from trusted policies, never
//! arbitrary evidence URLs. No content is executed and no review is submitted.
use super::{
    authority::{AuthorityRegistry, ReviewAuthority, ReviewMode, slug},
    verifier::{ReviewError, SourceDecision, SourceReviewer},
};
use openmis_domain::proposal::{CandidateIdentity, ReviewDecision, canonical_bundle};
use reqwest::{
    Client,
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use url::Url;

struct Registered {
    policy: ReviewAuthority,
    http: Client,
}
pub struct GithubReviewer {
    sources: BTreeMap<String, Registered>,
}
impl std::fmt::Debug for GithubReviewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GithubReviewer")
            .field("registered_authorities", &self.sources.keys())
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
impl GithubReviewer {
    /// Tokens arrive from the explicit composition boundary; no environment,
    /// credential discovery, default API address or ambient proxy is consulted.
    pub fn new(
        registry: &AuthorityRegistry,
        mut tokens: BTreeMap<String, String>,
    ) -> Result<Self, ReviewError> {
        let mut sources = BTreeMap::new();
        for policy in registry.policies() {
            let mut headers = HeaderMap::new();
            if let Some(token) = tokens.remove(&policy.id) {
                if token.is_empty() || token.len() > 8192 {
                    return Err(ReviewError::Configuration);
                }
                let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                    .map_err(|_| ReviewError::Configuration)?;
                value.set_sensitive(true);
                headers.insert(AUTHORIZATION, value);
            }
            let http = Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .https_only(registry.mode() == ReviewMode::Production)
                .user_agent("OpenMIS-source-review/1")
                .default_headers(headers)
                .timeout(Duration::from_secs(u64::from(policy.timeout_seconds)))
                .connect_timeout(Duration::from_secs(u64::from(
                    policy.timeout_seconds.min(5),
                )))
                .build()
                .map_err(|_| ReviewError::Configuration)?;
            sources.insert(
                policy.id.clone(),
                Registered {
                    policy: policy.clone(),
                    http,
                },
            );
        }
        if !tokens.is_empty() {
            return Err(ReviewError::Configuration);
        }
        Ok(Self { sources })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Base {
    repo: Repository,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Head {
    sha: String,
    repo: Option<Repository>,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Pull {
    number: u64,
    merged: bool,
    state: String,
    base: Base,
    head: Head,
    merge_commit_sha: Option<String>,
    #[serde(default)]
    draft: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct User {
    id: u64,
    login: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Review {
    id: u64,
    user: User,
    state: String,
    commit_id: String,
    submitted_at: Option<String>,
}
#[derive(Deserialize)]
struct Permission {
    permission: String,
    user: User,
}
fn commit(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn repository_name(value: &str) -> Result<(&str, &str), ReviewError> {
    let (owner, repo) = value.split_once('/').ok_or(ReviewError::Rejected)?;
    if !slug(owner) || !slug(repo) {
        return Err(ReviewError::Rejected);
    }
    Ok((owner, repo))
}
impl Registered {
    fn endpoint(&self, parts: &[&str], query: &[(&str, String)]) -> Result<Url, ReviewError> {
        let mut url = Url::parse(&self.policy.api_base).map_err(|_| ReviewError::Configuration)?;
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| ReviewError::Configuration)?;
            path.pop_if_empty();
            for part in parts {
                path.push(part);
            }
        }
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        Ok(url)
    }
    async fn bytes(
        &self,
        parts: &[&str],
        query: &[(&str, String)],
        raw: bool,
        limit: usize,
    ) -> Result<Vec<u8>, ReviewError> {
        let mut response = self
            .http
            .get(self.endpoint(parts, query)?)
            .header("X-GitHub-Api-Version", "2026-03-10")
            .header(
                "Accept",
                if raw {
                    "application/vnd.github.raw+json"
                } else {
                    "application/vnd.github+json"
                },
            )
            .send()
            .await
            .map_err(|_| ReviewError::Unavailable)?;
        if !response.status().is_success() {
            return Err(match response.status().as_u16() {
                401 | 403 | 429 | 500..=599 => ReviewError::Unavailable,
                _ => ReviewError::Rejected,
            });
        }
        if response
            .content_length()
            .is_some_and(|len| len > limit as u64)
        {
            return Err(ReviewError::Capacity);
        }
        let mut result = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ReviewError::Unavailable)?
        {
            if result.len() + chunk.len() > limit {
                return Err(ReviewError::Capacity);
            }
            result.extend_from_slice(&chunk);
        }
        Ok(result)
    }
    async fn json<T: serde::de::DeserializeOwned>(
        &self,
        parts: &[&str],
        query: &[(&str, String)],
    ) -> Result<T, ReviewError> {
        serde_json::from_slice(&self.bytes(parts, query, false, 8 * 1024 * 1024).await?)
            .map_err(|_| ReviewError::Rejected)
    }
    async fn pull(&self, number: u64) -> Result<Pull, ReviewError> {
        let (owner, repo) = self.policy.repository_parts()?;
        let pull: Pull = self
            .json(&["repos", owner, repo, "pulls", &number.to_string()], &[])
            .await?;
        if pull.number != number
            || pull.base.repo.id != self.policy.repository_id
            || !pull
                .base
                .repo
                .full_name
                .eq_ignore_ascii_case(&format!("{owner}/{repo}"))
            || !commit(&pull.head.sha)
            || pull.head.repo.as_ref().is_none_or(|r| r.id == 0)
            || pull.draft
            || pull.merged && pull.merge_commit_sha.as_deref().is_none_or(|s| !commit(s))
            || (!pull.merged && (self.policy.require_merge || pull.state != "open"))
        {
            return Err(ReviewError::Rejected);
        }
        Ok(pull)
    }
    async fn review(&self, number: u64, id: u64, head: &str) -> Result<Review, ReviewError> {
        let (owner, repo) = self.policy.repository_parts()?;
        let mut reviews = Vec::new();
        let mut seen = BTreeSet::new();
        for page in 1..=10 {
            let batch: Vec<Review> = self
                .json(
                    &[
                        "repos",
                        owner,
                        repo,
                        "pulls",
                        &number.to_string(),
                        "reviews",
                    ],
                    &[("per_page", "100".into()), ("page", page.to_string())],
                )
                .await?;
            if batch.len() > 100 || batch.iter().any(|r| !seen.insert(r.id)) {
                return Err(ReviewError::Rejected);
            }
            let complete = batch.len() < 100;
            reviews.extend(batch);
            if complete {
                let selected = reviews
                    .iter()
                    .find(|r| r.id == id)
                    .ok_or(ReviewError::Rejected)?;
                if selected.user.id == 0
                    || selected.user.kind.as_deref() != Some("User")
                    || !slug(&selected.user.login)
                    || selected.commit_id != head
                    || selected
                        .submitted_at
                        .as_deref()
                        .is_none_or(|s| chrono::DateTime::parse_from_rfc3339(s).is_err())
                {
                    return Err(ReviewError::Rejected);
                }
                let latest = reviews.iter().rev().find(|r| {
                    r.user.id == selected.user.id
                        && matches!(
                            r.state.as_str(),
                            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
                        )
                });
                if latest.is_some_and(|r| r.id != selected.id) {
                    return Err(ReviewError::Rejected);
                }
                return Ok(selected.clone());
            }
        }
        Err(ReviewError::Capacity)
    }
    async fn maintainer(&self, user: &User) -> Result<(), ReviewError> {
        let (owner, repo) = self.policy.repository_parts()?;
        let permission: Permission = self
            .json(
                &[
                    "repos",
                    owner,
                    repo,
                    "collaborators",
                    &user.login,
                    "permission",
                ],
                &[],
            )
            .await?;
        if permission.user.id != user.id
            || !permission.user.login.eq_ignore_ascii_case(&user.login)
            || !matches!(permission.permission.as_str(), "admin" | "write")
        {
            return Err(ReviewError::Rejected);
        }
        Ok(())
    }
    async fn artifact(
        &self,
        repository: &Repository,
        commit: &str,
        candidate: &CandidateIdentity,
    ) -> Result<(), ReviewError> {
        let (owner, repo) = repository_name(&repository.full_name)?;
        let read = |path: &str| {
            let mut parts = vec!["repos", owner, repo, "contents"];
            parts.extend(path.split('/'));
            parts.into_iter().map(str::to_owned).collect::<Vec<_>>()
        };
        let manifest_path = read(&self.policy.manifest_path);
        let bundle_path = read(&self.policy.bundle_path);
        let query = [("ref", commit.to_owned())];
        let identity: CandidateIdentity = serde_json::from_slice(
            &self
                .bytes(
                    &manifest_path.iter().map(String::as_str).collect::<Vec<_>>(),
                    &query,
                    true,
                    128 * 1024,
                )
                .await?,
        )
        .map_err(|_| ReviewError::Rejected)?;
        if &identity != candidate {
            return Err(ReviewError::Rejected);
        }
        let document = self
            .bytes(
                &bundle_path.iter().map(String::as_str).collect::<Vec<_>>(),
                &query,
                true,
                64 * 1024 * 1024,
            )
            .await?;
        let document = std::str::from_utf8(&document).map_err(|_| ReviewError::Rejected)?;
        let bundle = crate::model_bundle::parse(document).map_err(|_| ReviewError::Rejected)?;
        let canonical = canonical_bundle(&bundle).map_err(|_| ReviewError::Rejected)?;
        if format!("{:x}", Sha256::digest(&canonical)) != candidate.digest {
            return Err(ReviewError::Rejected);
        }
        Ok(())
    }
    async fn check(
        &self,
        candidate: &CandidateIdentity,
        uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        let reference = self.policy.review_reference(uri)?;
        let pull = self.pull(reference.pull).await?;
        let review = self
            .review(reference.pull, reference.review, &pull.head.sha)
            .await?;
        self.maintainer(&review.user).await?;
        self.artifact(
            pull.head.repo.as_ref().ok_or(ReviewError::Rejected)?,
            &pull.head.sha,
            candidate,
        )
        .await?;
        if pull.merged {
            self.artifact(
                &pull.base.repo,
                pull.merge_commit_sha
                    .as_deref()
                    .ok_or(ReviewError::Rejected)?,
                candidate,
            )
            .await?;
        }
        // Observe again after reading artifacts: changing heads, permissions,
        // dismissals and superseding decisions cannot reuse the initial result.
        if self.pull(reference.pull).await? != pull
            || self
                .review(reference.pull, reference.review, &pull.head.sha)
                .await?
                != review
        {
            return Err(ReviewError::Rejected);
        }
        self.maintainer(&review.user).await?;
        let decision = match review.state.as_str() {
            "APPROVED" => ReviewDecision::Approved,
            "CHANGES_REQUESTED" => ReviewDecision::ChangesRequested,
            "DISMISSED" | "COMMENTED" => ReviewDecision::Pending,
            _ => return Err(ReviewError::Rejected),
        };
        Ok(SourceDecision {
            reviewer_id: format!("github-user:{}", review.user.id),
            decision,
        })
    }
}
impl SourceReviewer for GithubReviewer {
    async fn check(
        &self,
        authority: &ReviewAuthority,
        candidate: &CandidateIdentity,
        uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        let source = self
            .sources
            .get(&authority.id)
            .ok_or(ReviewError::Configuration)?;
        if &source.policy != authority {
            return Err(ReviewError::Configuration);
        }
        tokio::time::timeout(
            Duration::from_secs(u64::from(authority.timeout_seconds)),
            source.check(candidate, uri),
        )
        .await
        .map_err(|_| ReviewError::Unavailable)?
    }
}
