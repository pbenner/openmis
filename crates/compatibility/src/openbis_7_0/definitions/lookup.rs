//! Bounded point lookups within the caller's authorized native snapshot.
use super::{catalog, rules, *};
use crate::openbis_7_0::records::ReadError;

pub async fn lookup_in(
    connection: &mut PgConnection,
    query: &DefinitionQuery,
    code: &str,
    max_bytes: usize,
) -> Result<Option<Definition>, ReadError> {
    if code.is_empty()
        || code.len() > 512
        || code.contains('\0')
        || !(1024..=64 * 1024 * 1024).contains(&max_bytes)
    {
        return Err(ReadError::Invalid);
    }
    let Some(head) = catalog::heads(connection, query, 0, 1, Some(code))
        .await?
        .pop()
    else {
        return Ok(None);
    };
    catalog::size(connection, query, head.id, max_bytes).await?;
    catalog::load(connection, query, &head).await.map(Some)
}
pub async fn behavior_named_in(
    connection: &mut PgConnection,
    name: &str,
) -> Result<Option<BehaviorReference>, MappingError> {
    if name.is_empty() || name.len() > 512 || name.contains('\0') {
        return Err(MappingError::InvalidBudget);
    }
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM scripts WHERE name=$1")
        .bind(name)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    match id {
        Some(id) => rules::behavior_in(connection, id).await.map(Some),
        None => Ok(None),
    }
}
