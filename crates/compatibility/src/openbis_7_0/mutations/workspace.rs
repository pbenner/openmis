//! Retained native guards for control-owned workflows. No workflow metadata is
//! written into the native schema or into research properties.
use super::{MutationError, locking, transaction};
use crate::openbis_7_0::{access::AccessDirectory, records::RecordKind};
use openmis_domain::authorization::Resource;
use sqlx::PgConnection;
use std::collections::BTreeSet;

/// Staging observation only; publication must use the retained-lock variant.
pub async fn observe_in(
    c: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
    now: i64,
    kind: RecordKind,
    id: &str,
) -> Result<Resource, MutationError> {
    if !matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
        return Err(MutationError::Invalid);
    }
    let context = access
        .current_in(c, actor)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .ok_or(MutationError::NotFound)?;
    Ok(locking::visible(c, &context, now, kind, id).await?.scope)
}

pub async fn workspace_in(
    c: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
    kind: RecordKind,
    id: &str,
) -> Result<Resource, MutationError> {
    if !matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
        return Err(MutationError::Invalid);
    }
    transaction::lock_access(c, false).await?;
    let (context, now) = transaction::context(c, access, actor).await?;
    let identities = BTreeSet::from([(kind, id.to_owned())]);
    let mut heads = locking::records(c, &context, now, &identities, &BTreeSet::new()).await?;
    Ok(heads.pop().ok_or(MutationError::NotFound)?.scope)
}
