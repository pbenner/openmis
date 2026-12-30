use super::*;

pub(super) async fn budget(
    c: &mut PgConnection,
    kind: AccessKind,
    id: &str,
    maximum: usize,
) -> Result<(), AccessReadError> {
    // Measure visible uncompressed profile fields inside PostgreSQL before
    // transferring them. Native metadata used only for revision hashing stays
    // on the database side; it is never returned as an administration profile.
    let bytes:Option<i64>=match kind{
        AccessKind::Identity=>sqlx::query_scalar("SELECT 1024::bigint+coalesce(octet_length(first_name),0)+coalesce(octet_length(last_name),0)+coalesce(octet_length(email),0)+octet_length(user_id) FROM persons WHERE id::text=$1").bind(id).fetch_optional(c).await,
        AccessKind::Group=>sqlx::query_scalar("SELECT 1024::bigint+octet_length(code)+coalesce(octet_length(description),0) FROM authorization_groups WHERE code=$1").bind(id).fetch_optional(c).await,
        AccessKind::Membership|AccessKind::Grant=>return Ok(()),
    }.map_err(|_|AccessReadError::Unavailable)?;
    if bytes.is_some_and(|n| n < 0 || n as u64 > maximum as u64) {
        return Err(AccessReadError::Capacity);
    }
    Ok(())
}
pub(super) async fn identifiers(
    c: &mut PgConnection,
    q: &AccessQuery,
    after: i64,
    limit: u32,
) -> Result<Vec<(i64, String)>, AccessReadError> {
    if let Some(group) = &q.group_id {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authorization_groups WHERE code=$1)")
                .bind(group)
                .fetch_one(&mut *c)
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
        if !exists {
            return Err(AccessReadError::NotFound);
        }
    }
    match q.kind{
        AccessKind::Identity=>sqlx::query_as("SELECT p.id,p.id::text FROM persons p WHERE p.id>$1 ORDER BY p.id LIMIT $2").bind(after).bind(i64::from(limit)).fetch_all(c).await,
        AccessKind::Group=>sqlx::query_as("SELECT id,code FROM authorization_groups WHERE id>$1 ORDER BY id LIMIT $2").bind(after).bind(i64::from(limit)).fetch_all(c).await,
        AccessKind::Membership=>sqlx::query_as("SELECT a.pers_id,a.ag_id::text||':'||a.pers_id::text FROM authorization_group_persons a JOIN authorization_groups g ON g.id=a.ag_id WHERE g.code=$1 AND a.pers_id>$2 ORDER BY a.pers_id LIMIT $3").bind(&q.group_id).bind(after).bind(i64::from(limit)).fetch_all(c).await,
        AccessKind::Grant=>sqlx::query_as("SELECT r.id,r.id::text FROM role_assignments r LEFT JOIN authorization_groups g ON g.id=r.ag_id_grantee WHERE r.id>$1 AND ($2::text IS NULL OR r.pers_id_grantee::text=$2 OR g.code=$2) ORDER BY r.id LIMIT $3").bind(after).bind(&q.subject_id).bind(i64::from(limit)).fetch_all(c).await,
    }.map_err(|_|AccessReadError::Unavailable)
}
