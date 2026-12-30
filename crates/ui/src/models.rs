//! Presentation of server-owned metadata activation observations.
use openmis_contracts::{dto, values::Presence};
pub fn link(id: &str) -> String {
    format!(
        "/models/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn preview_link(id: &str) -> String {
    format!(
        "/model-previews/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn source_label(source: &dto::ApprovedSchemaSource) -> String {
    match source {
        dto::ApprovedSchemaSource::CatalogRelease { schema_release_id } => {
            format!("Catalog release {}", schema_release_id.0)
        }
        dto::ApprovedSchemaSource::ApprovedProposal {
            proposal_id,
            candidate_revision,
        } => format!(
            "Proposal {} · candidate {}",
            proposal_id.0, candidate_revision.0
        ),
    }
}
pub fn source_link(source: &dto::ApprovedSchemaSource) -> String {
    match source {
        dto::ApprovedSchemaSource::CatalogRelease { schema_release_id } => {
            crate::catalog::release_link(&schema_release_id.0)
        }
        dto::ApprovedSchemaSource::ApprovedProposal { proposal_id, .. } => {
            crate::proposals::link(&proposal_id.0, None)
        }
    }
}
pub fn change_label(kind: &dto::ModelChangeKind) -> &'static str {
    use dto::ModelChangeKind::*;
    match kind {
        Addition => "Addition",
        Equivalent => "Unchanged",
        Update => "Update or removal",
        Conflict => "Conflict",
        Dependency => "Dependency",
    }
}
pub fn affected(change: &dto::ModelChange) -> &str {
    match &change.affected_record_count {
        Presence::Missing => "Not assessed",
        Presence::Present(n) => &n.0,
    }
}
/// Client expiry is an advisory guard. The server rechecks time, source review,
/// permissions, native revision and the transaction's exact immutable preview.
pub fn can_apply(
    preview: &dto::ModelPreview,
    writes_enabled: bool,
    pending: bool,
    expiry: Option<f64>,
    now: f64,
) -> bool {
    writes_enabled
        && !pending
        && preview.can_apply
        && preview.blockers.is_empty()
        && !preview.changes.iter().any(|change| change.blocking)
        && expiry.is_some_and(|expiry| expiry.is_finite() && now.is_finite() && expiry > now)
}
pub fn writable(caps: &dto::Capabilities) -> bool {
    caps.active_family == dto::CapabilitiesActiveFamily::Openmis
        && caps.write_mode == dto::CapabilitiesWriteMode::Enabled
        && !caps.model_revision.0.is_empty()
}

pub fn definition_label(path: &str) -> String {
    let Some(path_tokens) = path.strip_prefix("/definitions/") else {
        return path.into();
    };
    let parts: Vec<_> = path_tokens.split('/').collect();
    let [kind, owner, code] = parts.as_slice() else {
        return path.into();
    };
    let label = match *kind {
        "object" => "Object type",
        "collection" => "Collection type",
        "dataset" => "Dataset type",
        "property" => "Property",
        "assignment" => "Property assignment",
        "vocabulary" => "Vocabulary",
        "term" => "Vocabulary term",
        "behavior" => "Behavior",
        _ => return path.into(),
    };
    let decode = |s: &str| s.replace("~1", "/").replace("~0", "~");
    if owner.is_empty() {
        format!("{label}: {}", decode(code))
    } else {
        format!("{label}: {} · {}", decode(owner), decode(code))
    }
}
