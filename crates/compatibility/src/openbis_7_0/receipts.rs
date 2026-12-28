//! Read-only checks for coordinator recovery. These inspect committed native
//! state; callers must retain publication barriers and never expose these reads.
use super::{
    mutations::MutationError,
    records::RecordKind,
    relations::{NativeRelationKey, query},
};
use sqlx::PgConnection;

/// Native placement only, for trusted coordinator scope retention. It returns
/// no record contents and does not authorize public access on its own.
pub async fn scope_in(
    c: &mut PgConnection,
    kind: RecordKind,
    id: &str,
) -> Result<Option<openmis_domain::authorization::Resource>, MutationError> {
    Ok(super::records::query::head(c, kind, id)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .map(|h| h.scope))
}

pub async fn deleted_in(
    c: &mut PgConnection,
    kind: Option<RecordKind>,
    id: &str,
    purged: bool,
) -> Result<bool, MutationError> {
    if let Some(kind) = kind {
        let sql = match (kind, purged) {
            (RecordKind::Spaces, true) => "SELECT NOT EXISTS(SELECT 1 FROM spaces WHERE code=$1)",
            (RecordKind::Projects, true) => {
                "SELECT NOT EXISTS(SELECT 1 FROM projects WHERE perm_id=$1)"
            }
            (RecordKind::Collections, false) => {
                "SELECT EXISTS(SELECT 1 FROM experiments_all WHERE perm_id=$1 AND del_id IS NOT NULL)"
            }
            (RecordKind::Objects, false) => {
                "SELECT EXISTS(SELECT 1 FROM samples_all WHERE perm_id=$1 AND del_id IS NOT NULL)"
            }
            (RecordKind::Datasets, false) => {
                "SELECT EXISTS(SELECT 1 FROM data_all WHERE code=$1 AND del_id IS NOT NULL)"
            }
            _ => return Err(MutationError::Invalid),
        };
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(c)
            .await
            .map_err(|_| MutationError::Unavailable)
    } else {
        if !purged {
            return Err(MutationError::Invalid);
        }
        let key = NativeRelationKey::parse(id).map_err(|_| MutationError::Invalid)?;
        Ok(query::rows(c, None, None, Some(key), 1)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .is_empty())
    }
}
