//! Independently controlled source observations in an isolated fixture schema.
//! Runtime accounts can read evidence, but only the external fixture operator
//! writes it. No repository is contacted and no real maintainer approval is claimed.
use super::settings::ControlledAuthority;
use openmis_domain::{
    metadata::{
        bundle::{Inventory, ModelBundle},
        semantic_validation::BundleEnvironment,
    },
    proposal::{CandidateIdentity, ReviewDecision, canonical_bundle},
};
use openmis_server::review::{
    authority::ReviewAuthority,
    verifier::{ReviewError, SourceDecision, SourceReviewer},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(super) fn inventory_digest(inventory: &Inventory) -> Result<String, ReviewError> {
    serde_json::to_vec(inventory)
        .map(|v| sha(&v))
        .map_err(|_| ReviewError::Invalid)
}
#[derive(Clone, Default)]
pub(super) struct Inventories(Arc<RwLock<BTreeSet<String>>>);
impl Inventories {
    pub fn register(&self, bundle: &ModelBundle) -> Result<(), ReviewError> {
        self.0
            .write()
            .map_err(|_| ReviewError::Unavailable)?
            .insert(inventory_digest(&bundle.inventory)?);
        Ok(())
    }
    pub fn contains(&self, bundle: &ModelBundle) -> bool {
        inventory_digest(&bundle.inventory)
            .ok()
            .is_some_and(|d| self.0.read().is_ok_and(|set| set.contains(&d)))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    format: String,
    repository: String,
    repository_id: u64,
    policy_revision: String,
    candidate: CandidateIdentity,
    bundle: ModelBundle,
    reviewer: String,
    maintainer: bool,
    decision: ReviewDecision,
    available: bool,
    revoked: bool,
    expires_at: i64,
}
#[derive(Clone)]
pub(super) struct Source {
    pool: PgPool,
    authorities: BTreeMap<String, ControlledAuthority>,
    pub inventories: Inventories,
}
impl Source {
    pub fn new(
        pool: PgPool,
        authorities: Vec<ControlledAuthority>,
        inventories: Inventories,
    ) -> Self {
        Self {
            pool,
            authorities: authorities
                .into_iter()
                .map(|a| (a.policy.id.clone(), a))
                .collect(),
            inventories,
        }
    }
    async fn observe(
        &self,
        a: &ReviewAuthority,
        c: &CandidateIdentity,
        uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        let policy = self.authorities.get(&a.id).ok_or(ReviewError::Rejected)?;
        if !a.fixture_only || &policy.policy != a {
            return Err(ReviewError::Rejected);
        }
        a.review_reference(uri)?;
        let row:Option<(i64,Option<String>)>=sqlx::query_as("SELECT octet_length(document)::bigint,CASE WHEN octet_length(document)<=67108864 THEN document END FROM openmis_governance_fixture.source_reviews WHERE authority_id=$1 AND evidence_uri=$2")
            .bind(&a.id).bind(uri).fetch_optional(&self.pool).await.map_err(|_|ReviewError::Unavailable)?;
        let (size, document) = row.ok_or(ReviewError::Unavailable)?;
        if size > 64 * 1024 * 1024 {
            return Err(ReviewError::Capacity);
        }
        let document = document.ok_or(ReviewError::Unavailable)?;
        let o: Observation = serde_json::from_str(&document).map_err(|_| ReviewError::Rejected)?;
        if !o.available {
            return Err(ReviewError::Unavailable);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ReviewError::Unavailable)?
            .as_secs();
        if o.format != "openmis.controlled-source-review/1"
            || o.repository != a.repository
            || o.repository_id != a.repository_id
            || o.policy_revision != a.revision
            || &o.candidate != c
            || o.revoked
            || !o.maintainer
            || !policy.maintainers.contains(&o.reviewer)
            || o.expires_at < 0
            || now >= o.expires_at as u64
        {
            return Err(ReviewError::Rejected);
        }
        let canonical = canonical_bundle(&o.bundle).map_err(|_| ReviewError::Rejected)?;
        if sha(&canonical) != c.digest {
            return Err(ReviewError::Rejected);
        }
        // Independent source-package content must obey the same strict contract.
        openmis_server::model_bundle::parse(
            std::str::from_utf8(&canonical).map_err(|_| ReviewError::Rejected)?,
        )
        .map_err(|_| ReviewError::Rejected)?;
        if o.decision == ReviewDecision::Approved {
            self.inventories.register(&o.bundle)?;
        }
        Ok(SourceDecision {
            reviewer_id: o.reviewer,
            decision: o.decision,
        })
    }
}
impl SourceReviewer for Source {
    async fn check(
        &self,
        a: &ReviewAuthority,
        c: &CandidateIdentity,
        uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        let result = self.observe(a, c, uri).await;
        let outcome = match &result {
            Ok(d) => format!("{:?}", d.decision),
            Err(e) => format!("{e:?}"),
        };
        sqlx::query("INSERT INTO openmis_governance_fixture.source_checks(authority_id,candidate_revision,evidence_uri,outcome) VALUES($1,$2,$3,$4)")
            .bind(&a.id).bind(&c.revision).bind(uri).bind(outcome).execute(&self.pool).await.map_err(|_|ReviewError::Unavailable)?;
        result
    }
}

/// The fixture uses already measured adapter semantics and explicitly observed
/// native dependencies. Source artifact inventories are registered separately.
#[derive(Clone)]
pub(super) struct Environment {
    pub inventories: Inventories,
    pub native: BTreeSet<(
        openmis_domain::metadata::semantic_validation::DefinitionKind,
        String,
    )>,
}
impl BundleEnvironment for Environment {
    fn native_namespace(&self, n: &str) -> Option<String> {
        matches!(n, "openbis" | "bam-masterdata").then(|| "openbis".into())
    }
    fn supports_capability(&self, c: &str) -> bool {
        matches!(
            c,
            "openmis.model/base/1"
                | "openmis.model/object-reference/1"
                | "openmis.model/json/1"
                | "openmis.model/units-pint/1"
                | openmis_compatibility::openbis_7_0::bam_behaviors::DATE_RANGE_CAPABILITY
        )
    }
    fn unit_capability(&self, syntax: &str) -> Option<&str> {
        (syntax == "pint").then_some("openmis.model/units-pint/1")
    }
    fn verifies_behavior(&self, b: &openmis_domain::metadata::bundle::BehaviorReference) -> bool {
        use openmis_compatibility::openbis_7_0::bam_behaviors::*;
        b.r#ref.code.0 == DATE_RANGE_NAME
            && b.source_reference == DATE_RANGE_NAME
            && b.kind == openmis_domain::metadata::bundle::BehaviorReferenceKind::EntityValidation
            && matches!(&b.source_code_digest,openmis_domain::metadata::bundle::Nullable::Value(d) if d.value==DATE_RANGE_SHA256)
            && b.required_capability.0 == DATE_RANGE_CAPABILITY
    }
    fn verifies_inventory(&self, b: &ModelBundle) -> bool {
        self.inventories.contains(b)
    }
    fn dependency(
        &self,
        _d: &openmis_domain::metadata::bundle::Dependency,
    ) -> Option<openmis_domain::metadata::semantic_validation::ResolvedDependency<'_>> {
        None
    }
    fn native_reference(
        &self,
        k: openmis_domain::metadata::semantic_validation::DefinitionKind,
        r: &openmis_domain::metadata::bundle::DefinitionRef,
    ) -> bool {
        self.native_namespace(&r.namespace.0).is_some()
            && self.native.contains(&(k, r.code.0.clone()))
    }
    fn supports_definition(
        &self,
        _k: openmis_domain::metadata::semantic_validation::DefinitionKind,
        _d: &serde_json::Value,
    ) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_source_inventory_and_native_projection_are_complete() {
        let bundle = openmis_server::model_bundle::parse(include_str!(
            "../../../../../fixtures/metadata/forms.bundle.json"
        ))
        .unwrap();
        let inventories = Inventories::default();
        inventories.register(&bundle).unwrap();
        let environment = Environment {
            inventories,
            native: BTreeSet::new(),
        };
        openmis_domain::metadata::semantic_validation::validate_bundle(&bundle, &environment)
            .unwrap();
        let projected = openmis_compatibility::openbis_7_0::model_projection::project(
            &bundle,
            openmis_compatibility::openbis_7_0::model_projection::SourceSemantics::NativeDeclarations,
        ).unwrap();
        assert_eq!(projected.len(), 13);
    }

    #[test]
    fn file_dataset_source_inventory_and_native_projection_are_complete() {
        let bundle = openmis_server::model_bundle::parse(include_str!(
            "../../../../../fixtures/metadata/files.bundle.json"
        ))
        .unwrap();
        let inventories = Inventories::default();
        inventories.register(&bundle).unwrap();
        let environment = Environment {
            inventories,
            native: BTreeSet::new(),
        };
        openmis_domain::metadata::semantic_validation::validate_bundle(&bundle, &environment)
            .unwrap();
        let projected = openmis_compatibility::openbis_7_0::model_projection::project(
            &bundle,
            openmis_compatibility::openbis_7_0::model_projection::SourceSemantics::NativeDeclarations,
        ).unwrap();
        assert_eq!(projected.len(), 8);
    }
}
