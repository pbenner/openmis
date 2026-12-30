//! Deterministic, offline contribution export. Source-relative artifact paths
//! belong to trusted review policies; exporting never performs a submission.
mod diff;
use super::{
    authority::{AuthorityBindings, AuthorityRegistry},
    verifier::ReviewError,
};
use openmis_contracts::{Wire, dto};
use openmis_domain::{
    catalog::CatalogRelease,
    proposal::{Proposal, candidate_identity, canonical_bundle},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub struct SourceArtifact<'a> {
    pub release: &'a CatalogRelease,
    pub document: &'a str,
}
pub fn export(
    proposal: &Proposal,
    sources: &[SourceArtifact<'_>],
    registry: &AuthorityRegistry,
) -> Result<dto::SchemaReviewPackage, ReviewError> {
    if sources.is_empty()
        || sources.len() > 512
        || sources.iter().map(|s| s.document.len()).sum::<usize>() > 512 * 1024 * 1024
    {
        return Err(ReviewError::Capacity);
    }
    let ids: BTreeSet<_> = sources.iter().map(|s| s.release.id()).collect();
    if ids.len() != sources.len()
        || ids
            != proposal
                .lineage
                .release_ids
                .iter()
                .map(String::as_str)
                .collect()
    {
        return Err(ReviewError::Rejected);
    }
    let releases: Vec<_> = sources.iter().map(|s| s.release.clone()).collect();
    let bindings = AuthorityBindings::from_releases(&releases)?;
    registry.check(proposal, &bindings)?;
    let identity = candidate_identity(&proposal.draft, &releases, |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .map_err(|_| ReviewError::Invalid)?;
    if identity != proposal.candidate {
        return Err(ReviewError::Rejected);
    }
    let document =
        canonical_bundle(&proposal.draft.candidate_bundle).map_err(|_| ReviewError::Capacity)?;
    let document = std::str::from_utf8(&document).map_err(|_| ReviewError::Invalid)?;
    crate::model_bundle::parse(document).map_err(|_| ReviewError::Invalid)?;
    let candidate = serde_json::from_str(document).map_err(|_| ReviewError::Invalid)?;
    diff::validate_keys(&candidate)?;
    let mut changes = diff::Changes::default();
    let mut ordered: Vec<_> = sources.iter().collect();
    ordered.sort_by_key(|s| s.release.id());
    for source in ordered {
        if source.document.len() > 64 * 1024 * 1024
            || format!("{:x}", Sha256::digest(source.document.as_bytes()))
                != source.release.content_digest()
        {
            return Err(ReviewError::Rejected);
        }
        let bundle =
            crate::model_bundle::parse(source.document).map_err(|_| ReviewError::Rejected)?;
        let base = serde_json::to_value(bundle).map_err(|_| ReviewError::Invalid)?;
        diff::validate_keys(&base)?;
        changes.compare(source.release.id(), &base, &candidate)?;
    }
    let mut instructions = vec![
        "Export only: submit through each source repository's contribution workflow. No external message or pull request has been sent.".to_owned(),
        "Native compatibility and existing-record impact are not assessed by this source diff. Approval still requires a separate compatible activation preview; removal entries remain blocking until that assessment.".to_owned(),
        format!("Candidate {} has canonical bundle SHA-256 {}. Base identities and digests: {}.", identity.revision, identity.digest, serde_json::to_string(&identity.bases).map_err(|_|ReviewError::Invalid)?),
        "The contribution artifact is the complete declarative ModelBundle, including source locations, inheritance, assignments, raw metadata and behavior references. Keep these semantics when preparing the source repository's native contribution; this export does not execute or regenerate upstream implementation code.".to_owned(),
    ];
    for id in &proposal.lineage.authority_ids {
        let policy = registry.policy(id).ok_or(ReviewError::Unavailable)?;
        instructions.push(format!(
            "Authority {} (policy {}): open a contribution to {}. Include contribution_artifact as JSON at source-relative path {} and the following exact candidate identity JSON at {}: {}. Request an explicit maintainer review of this exact commit and record its pull-request review URL. {} Every affected authority must approve; local administrator approval is insufficient.",
            policy.id, policy.revision, policy.repository, policy.bundle_path, policy.manifest_path,
            serde_json::to_string(&identity).map_err(|_|ReviewError::Invalid)?,
            if policy.require_merge { "This policy also requires a merge preserving both artifacts." } else { "Approval may be verified before merge." },
        ));
    }
    let public = crate::services::proposals::representation::proposal(proposal)
        .map_err(|_| ReviewError::Invalid)?;
    let output = json!({"proposal":public,"diff":changes.values(),"source_submission_instructions":instructions,"contribution_artifact":candidate});
    let output = output.to_string();
    if output.len() > 192 * 1024 * 1024 {
        return Err(ReviewError::Capacity);
    }
    dto::SchemaReviewPackage::from_json(&output).map_err(|_| ReviewError::Invalid)
}
