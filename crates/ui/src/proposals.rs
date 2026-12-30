//! Inactive declarative candidates. These helpers confer no review authority,
//! independent source evidence, or native compatibility.
use openmis_contracts::{bundle as b, dto};
mod definitions;
pub use definitions::*;

pub const REVIEW_FILENAME: &str = "openmis-schema-review-package.json";
pub fn link(id: &str, revision: Option<&str>) -> String {
    let encode = |s: &str| {
        percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
    };
    let path = format!("/schema-proposals/{}", encode(id));
    revision.map_or(path.clone(), |r| format!("{path}/revisions/{}", encode(r)))
}
pub fn draft(proposal: &dto::SchemaProposal) -> dto::SchemaProposalDraftRequest {
    dto::SchemaProposalDraftRequest {
        title: proposal.title.clone(),
        rationale: proposal.rationale.clone(),
        base_schema_release_ids: proposal.base_schema_release_ids.clone(),
        candidate_bundle: proposal.candidate_bundle.clone(),
    }
}
pub fn state_label(state: &dto::SchemaProposalState) -> &'static str {
    use dto::SchemaProposalState::*;
    match state {
        Draft => "Draft",
        InReview => "In review",
        ChangesRequested => "Changes requested",
        Rejected => "Rejected",
        Approved => "Source-approved",
        Superseded => "Superseded",
    }
}
pub fn decision_label(state: &dto::SchemaReviewEvidenceDecision) -> &'static str {
    use dto::SchemaReviewEvidenceDecision::*;
    match state {
        Approved => "Approved",
        ChangesRequested => "Changes requested",
        Rejected => "Rejected",
        Pending => "Pending",
    }
}
pub fn verification_label(state: &dto::SchemaReviewEvidenceVerificationState) -> &'static str {
    use dto::SchemaReviewEvidenceVerificationState::*;
    match state {
        Verified => "Verified",
        Unverified => "Unverified",
        Unavailable => "Verification unavailable",
    }
}
pub fn same_draft(proposal: &dto::SchemaProposal, draft: &dto::SchemaProposalDraftRequest) -> bool {
    proposal.title == draft.title
        && proposal.rationale == draft.rationale
        && proposal.base_schema_release_ids == draft.base_schema_release_ids
        && proposal.candidate_bundle == draft.candidate_bundle
}
pub fn validate_draft(draft: &dto::SchemaProposalDraftRequest) -> Result<(), &'static str> {
    if draft.title.trim().is_empty() || draft.title.chars().count() > 512 {
        return Err("Enter a proposal title of up to 512 characters.");
    }
    if draft.rationale.trim().is_empty() || draft.rationale.chars().count() > 65536 {
        return Err("Describe why these changes are needed (up to 65,536 characters).");
    }
    if draft.base_schema_release_ids.is_empty() || draft.base_schema_release_ids.len() > 64 {
        return Err("Choose an available base metadata model.");
    }
    Ok(())
}
pub fn evidence_uris(text: &str) -> Result<Vec<String>, &'static str> {
    let mut uris = Vec::new();
    for value in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if crate::catalog::source_link(value).is_none() || value.len() > 2048 {
            return Err("Enter one HTTPS evidence link per line, without credentials.");
        }
        if !uris.iter().any(|u| u == value) {
            uris.push(value.to_owned());
        }
    }
    if uris.is_empty() || uris.len() > 64 {
        return Err("Provide between 1 and 64 source review evidence links.");
    }
    Ok(uris)
}
/// An edit updates structural inventory only. The original source provenance
/// remains intact and must never be treated as evidence for the changed content.
pub fn edited(bundle: &mut b::ModelBundle) {
    bundle.inventory.method = b::InventoryMethod::ProposedDeclarativeSource;
    let d = &bundle.definitions;
    bundle.inventory.normalized_counts = b::NormalizedCounts {
        entity_types: d.entity_types.len().into(),
        property_definitions: d.property_definitions.len().into(),
        property_assignments: d.property_assignments.len().into(),
        vocabularies: d.vocabularies.len().into(),
        vocabulary_terms: d.vocabulary_terms.len().into(),
        behavior_references: d.behavior_references.len().into(),
    };
    bundle.inventory.source_counts = b::SourceCounts {
        object_definitions: d
            .entity_types
            .iter()
            .filter(|t| t.r#ref.kind == b::EntityTypeRefKind::Object)
            .count()
            .into(),
        collection_definitions: d
            .entity_types
            .iter()
            .filter(|t| t.r#ref.kind == b::EntityTypeRefKind::Collection)
            .count()
            .into(),
        dataset_definitions: d
            .entity_types
            .iter()
            .filter(|t| t.r#ref.kind == b::EntityTypeRefKind::Dataset)
            .count()
            .into(),
        vocabulary_definitions: d.vocabularies.len().into(),
        vocabulary_terms: d.vocabulary_terms.len().into(),
        declared_property_assignments: bundle
            .inventory
            .mappings
            .iter()
            .filter(|m| m.source_kind == b::InventoryMappingSourceKind::PropertyAssignment)
            .count()
            .into(),
    };
}
