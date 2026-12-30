//! Trusted source resolution for authorized model administration services. This
//! is not a request handler: callers enforce native administration permission and
//! publication barriers. The wire source selector never accepts a raw bundle.
use crate::review::{
    authority::{AuthorityBindings, ReviewMode},
    verifier::{ReviewError, SourceReviewer, Verifier},
};
use openmis_contracts::dto;
use openmis_coordination::control::ControlStore;
use openmis_domain::{
    catalog::CatalogRelease,
    metadata::bundle::ModelBundle,
    proposal::{ProposalState, ReviewEvidence, candidate_identity},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, time::Duration};

/// No deserializer or caller-facing constructor: only verified resolution creates
/// this value. Compatibility/impact validation remains a distinct requirement.
pub struct ResolvedSource {
    source: dto::ApprovedSchemaSource,
    repositories: BTreeSet<String>,
    bundle: ModelBundle,
    bundle_revision: String,
    proposal_resource_revision: Option<String>,
    review_evidence: Vec<ReviewEvidence>,
    catalog_release: CatalogRelease,
    fresh_until: Option<i64>,
}
impl ResolvedSource {
    pub fn catalog_release(&self) -> &CatalogRelease {
        &self.catalog_release
    }
    pub fn fresh_until(&self) -> Option<i64> {
        self.fresh_until
    }
    pub fn repositories(&self) -> &BTreeSet<String> {
        &self.repositories
    }
    pub fn source(&self) -> &dto::ApprovedSchemaSource {
        &self.source
    }
    pub fn bundle(&self) -> &ModelBundle {
        &self.bundle
    }
    pub fn bundle_revision(&self) -> &str {
        &self.bundle_revision
    }
    pub fn proposal_resource_revision(&self) -> Option<&str> {
        self.proposal_resource_revision.as_deref()
    }
    pub fn review_evidence(&self) -> &[ReviewEvidence] {
        &self.review_evidence
    }
}
mod catalog;
pub async fn resolve<S: SourceReviewer>(
    control: &ControlStore,
    verifier: &Verifier<S>,
    source: &dto::ApprovedSchemaSource,
) -> Result<ResolvedSource, ReviewError> {
    tokio::time::timeout(
        Duration::from_secs(60),
        resolve_in(control, verifier, source),
    )
    .await
    .map_err(|_| ReviewError::Unavailable)?
}
async fn resolve_in<S: SourceReviewer>(
    control: &ControlStore,
    verifier: &Verifier<S>,
    source: &dto::ApprovedSchemaSource,
) -> Result<ResolvedSource, ReviewError> {
    match source {
        dto::ApprovedSchemaSource::CatalogRelease { schema_release_id } => {
            let (release, bundle, _) =
                catalog::load(control, &schema_release_id.0, verifier.mode()).await?;
            let (review_evidence, fresh_until) = if let Some(origin) = release.reviewed_origin() {
                let record = control
                    .proposal_record(
                        &origin.proposal_id,
                        Some(&origin.proposal_resource_revision),
                    )
                    .await
                    .map_err(|_| ReviewError::Unavailable)?;
                let (facts, until, _, _) = verify_record(control, verifier, &record).await?;
                (facts, Some(until))
            } else {
                (vec![], None)
            };
            Ok(ResolvedSource {
                source: source.clone(),
                bundle,
                bundle_revision: release.id().into(),
                repositories: release.source_repositories(),
                catalog_release: release,
                fresh_until,
                proposal_resource_revision: None,
                review_evidence,
            })
        }
        dto::ApprovedSchemaSource::ApprovedProposal {
            proposal_id,
            candidate_revision,
        } => {
            let record = control
                .proposal_record(&proposal_id.0, None)
                .await
                .map_err(|_| ReviewError::Unavailable)?;
            if record.state != ProposalState::Approved
                || record.candidate.revision != candidate_revision.0
            {
                return Err(ReviewError::Rejected);
            }
            let (facts, until, releases, fixture) =
                verify_record(control, verifier, &record).await?;
            let catalog_release = CatalogRelease::reviewed(&record, &releases, fixture, |b| {
                format!("{:x}", Sha256::digest(b))
            })
            .map_err(|_| ReviewError::Rejected)?;
            if control
                .proposal_record(&proposal_id.0, None)
                .await
                .map_err(|_| ReviewError::Unavailable)?
                .revision
                != record.revision
            {
                return Err(ReviewError::Stale);
            }
            Ok(ResolvedSource {
                source: source.clone(),
                repositories: releases
                    .iter()
                    .flat_map(CatalogRelease::source_repositories)
                    .collect(),
                bundle: record.draft.candidate_bundle,
                bundle_revision: record.candidate.revision,
                proposal_resource_revision: Some(record.revision),
                review_evidence: facts,
                catalog_release,
                fresh_until: Some(until),
            })
        }
    }
}

async fn verify_record<S: SourceReviewer>(
    control: &ControlStore,
    verifier: &Verifier<S>,
    record: &openmis_domain::proposal::Proposal,
) -> Result<(Vec<ReviewEvidence>, i64, Vec<CatalogRelease>, bool), ReviewError> {
    if control
        .current_proposal_lineage(record)
        .await
        .map_err(|_| ReviewError::Unavailable)?
        != record.lineage
    {
        return Err(ReviewError::Rejected);
    }
    if record.lineage.release_ids.len() > 512 {
        return Err(ReviewError::Capacity);
    }
    let mut releases = Vec::new();
    let mut fixture = false;
    for id in &record.lineage.release_ids {
        let (release, _, is_fixture) = catalog::load(control, id, verifier.mode()).await?;
        fixture |= is_fixture;
        releases.push(release);
    }
    let identity = candidate_identity(&record.draft, &releases, |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .map_err(|_| ReviewError::Rejected)?;
    if identity != record.candidate {
        return Err(ReviewError::Rejected);
    }
    let bindings = AuthorityBindings::from_releases(&releases)?;
    let uris: Vec<_> = record
        .review_evidence
        .iter()
        .map(|f| f.evidence_uri.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let report = verifier
        .verify(
            record,
            &bindings,
            &uris,
            chrono::Utc::now().timestamp_micros(),
        )
        .await?;
    if !report.approved() {
        if report.facts().iter().any(|f| {
            f.verification_state == openmis_domain::proposal::VerificationState::Unavailable
        }) {
            return Err(ReviewError::Unavailable);
        }
        return Err(ReviewError::Rejected);
    }
    let until = verifier.fresh_until(
        record,
        &bindings,
        report.facts(),
        chrono::Utc::now().timestamp_micros(),
    )?;
    Ok((report.facts().to_vec(), until, releases, fixture))
}
