//! Native request confinement, independent of UI input validation.
use crate::{Error, profiles::Profile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;
mod contract {
    include!(concat!(env!("OUT_DIR"), "/routes.rs"));
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeRequest {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
}
pub struct Policy {
    profile: Profile,
    operations: Option<BTreeSet<String>>,
}
impl Policy {
    // Matches the largest public proposal input. File payloads have a separate
    // streaming channel and never enter this JSON bridge.
    pub const MAX_REQUEST_BYTES: usize = 72 * 1024 * 1024;
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            operations: None,
        }
    }
    pub fn profile(&self) -> &Profile {
        &self.profile
    }
    pub fn authorize(&self, r: &BridgeRequest) -> Result<Url, Error> {
        if !matches!(
            r.method.as_str(),
            "GET" | "POST" | "PATCH" | "DELETE" | "PUT"
        ) || r.url.len() > 16_384
            || r.url.bytes().any(|b| b.is_ascii_control())
            || r.url.contains('\\')
        {
            return Err(Error::Forbidden);
        }
        if r.body
            .as_ref()
            .is_some_and(|body| body.len() > Self::MAX_REQUEST_BYTES)
            || r.headers.len() > 8
        {
            return Err(Error::Capacity);
        }
        let base = Url::parse(self.profile.api_base()).map_err(|_| Error::Configuration)?;
        let target = Url::parse(&r.url).map_err(|_| Error::Forbidden)?;
        if base.origin() != target.origin()
            || !target.path().starts_with(base.path())
            || !target.username().is_empty()
            || target.password().is_some()
            || target.fragment().is_some()
            || r.url != target.as_str()
        {
            return Err(Error::Forbidden);
        }
        let lower = target.path().to_ascii_lowercase();
        if lower.contains("%00")
            || lower.contains("%5c")
            || lower.contains("%0a")
            || lower.contains("%0d")
        {
            return Err(Error::Forbidden);
        }
        let mut names = BTreeSet::new();
        for (name, value) in &r.headers {
            let name = name.to_ascii_lowercase();
            if !matches!(
                name.as_str(),
                "accept" | "content-type" | "if-match" | "idempotency-key" | "range" | "if-range"
            ) || !names.insert(name)
                || value.len() > 4096
                || value.chars().any(char::is_control)
            {
                return Err(Error::Forbidden);
            }
        }
        self.operation(&r.method, &target)?;
        Ok(target)
    }
    pub fn operation(&self, method: &str, target: &Url) -> Result<&'static str, Error> {
        let base = Url::parse(self.profile.api_base()).map_err(|_| Error::Configuration)?;
        let relative = target
            .path()
            .strip_prefix(base.path())
            .ok_or(Error::Forbidden)?;
        let segments: Vec<_> = relative.split('/').collect();
        contract::ROUTES
            .iter()
            .find_map(|(verb, path, operation)| {
                let pattern: Vec<_> = path.trim_start_matches('/').split('/').collect();
                (method == *verb
                    && pattern.len() == segments.len()
                    && pattern.iter().zip(&segments).all(|(expected, actual)| {
                        expected == actual
                            || (expected.starts_with('{')
                                && expected.ends_with('}')
                                && !actual.is_empty())
                    }))
                .then_some(*operation)
            })
            .ok_or(Error::Forbidden)
    }
    pub fn negotiate(&mut self, version: &str, operations: &[String]) -> Result<(), Error> {
        self.operations = None;
        if version != "1"
            || operations.len() > 1024
            || operations.iter().any(|v| !super::profiles::identifier(v))
        {
            return Err(Error::Incompatible);
        }
        self.operations = Some(operations.iter().cloned().collect());
        Ok(())
    }
    pub fn require_operation(&self, operation: &str) -> Result<(), Error> {
        if self
            .operations
            .as_ref()
            .is_some_and(|ops| ops.contains(operation))
        {
            Ok(())
        } else {
            Err(Error::Incompatible)
        }
    }
    pub fn invalidate(&mut self) {
        self.operations = None;
    }
}
