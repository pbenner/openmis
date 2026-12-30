//! Reloads expose retained inputs only after current record and reference checks.
use super::Loaded;
use crate::{
    forms::{
        reconcile::{self, Review},
        reconcile_workspace::{WorkspaceDraft, WorkspaceReview},
        save::Draft,
    },
    transport::{Client, UiError},
};
use openmis_contracts::{dto, values::Presence};
fn revoked(error: &UiError) -> bool {
    error.unauthenticated()
        || matches!(error,UiError::Problem(p) if matches!(p.status.as_u64(),Some(403|404)))
}
pub(super) async fn research(client: Client, local: Draft) -> Result<Loaded, UiError> {
    let result = async {
        let original = local.original.as_ref().ok_or(UiError::Protocol)?;
        let record = client.get_entity(&original.kind, &original.id.0).await?;
        if record.id != original.id || record.kind != original.kind {
            return Err(UiError::Protocol);
        }
        let fresh = super::super::record_new::load::guided_form(
            client.clone(),
            original.kind.clone(),
            local.model.type_code.clone(),
            Some(record),
            local.model.process_context.clone(),
        )
        .await?;
        let allowed = reconcile::authorized(&client, &local, &fresh).await?;
        Review::new(local.clone(), fresh, &allowed).map_err(|_| UiError::Protocol)
    }
    .await;
    match result {
        Ok(review) => Ok(Loaded::Reconciliation(Box::new(review))),
        Err(e) if revoked(&e) => Err(e),
        Err(e) => Ok(Loaded::RetryResearch(Box::new(local), e)),
    }
}
pub(super) async fn workspace(client: Client, local: WorkspaceDraft) -> Result<Loaded, UiError> {
    let result = async {
        let latest = client
            .get_entity(&local.original.kind, &local.original.id.0)
            .await?;
        let allowed = if let Some(p) = &local.placement
            && p.kind == dto::PlacementKind::Space
            && let Presence::Present(id) = &p.parent_id
        {
            reconcile::access(&client, &dto::EntityKind::Spaces, &id.0).await?
        } else {
            false
        };
        WorkspaceReview::new(local.clone(), latest, allowed).map_err(|_| UiError::Protocol)
    }
    .await;
    match result {
        Ok(review) => Ok(Loaded::WorkspaceReconciliation(Box::new(review))),
        Err(e) if revoked(&e) => Err(e),
        Err(e) => Ok(Loaded::RetryWorkspace(Box::new(local), e)),
    }
}
