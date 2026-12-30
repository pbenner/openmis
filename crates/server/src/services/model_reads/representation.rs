use super::*;
use openmis_contracts::values::Nullable;
pub(super) fn entry(row: &ModelReadRow) -> dto::SchemaCatalogEntry {
    let r = &row.release;
    dto::SchemaCatalogEntry {
        id: dto::Id(r.id().into()),
        provider: r.provider().into(),
        package_id: r.package_id().into(),
        generation: r.generation().into(),
        version: r.version().into(),
        source_repository: r.source_repository().into(),
        source_revision: r.source_revision().into(),
        content_digest: r.content_digest().into(),
        authority_ids: r.authority_ids().iter().cloned().map(dto::Id).collect(),
        approval_basis: if r.reviewed_origin().is_some() {
            dto::SchemaCatalogEntryApprovalBasis::VerifiedMaintainerReview
        } else {
            dto::SchemaCatalogEntryApprovalBasis::UpstreamRelease
        },
        availability: if row.active {
            dto::SchemaCatalogEntryAvailability::Active
        } else {
            dto::SchemaCatalogEntryAvailability::Available
        },
        required_capabilities: row.required_capabilities.clone(),
        proposal_id: r
            .reviewed_origin()
            .map_or(Nullable::Null, |o| Nullable::Value(o.proposal_id.clone())),
    }
}
pub(super) fn application(row: &ModelReadRow) -> Result<dto::ModelApplication, ReadError> {
    serde_json::from_value(row.application.clone().ok_or(ReadError::Unavailable)?)
        .map_err(|_| ReadError::Unavailable)
}
pub(super) fn installed(row: &ModelReadRow) -> Result<dto::InstalledModel, ReadError> {
    let a = application(row)?;
    Ok(dto::InstalledModel {
        id: a.model_id,
        package_id: row.release.package_id().into(),
        version: row.release.version().into(),
        source_revision: a.source_revision,
        model_revision: a.model_revision,
        installed_at: a.applied_at,
        installed_by: a.actor_id,
        required_capabilities: row.required_capabilities.clone(),
    })
}
