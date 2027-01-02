//! A space code is its stable public ID. All writes participate in the caller's transaction.
use openmis_domain::entities::{Attribution, mutations::normalize_code, organization::Space};
use serde_json::Value;
use sqlx::{PgConnection, Row, postgres::PgRow};

pub fn validate(v: &Value) -> Option<(String, Option<String>)> {
    if v.as_object()?
        .keys()
        .any(|k| !matches!(k.as_str(), "code" | "description"))
    {
        return None;
    }
    let code = normalize_code(v.get("code")?.as_str()?).ok()?;
    let description = match v.get("description") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.contains('\0') => Some(s.clone()),
        _ => return None,
    };
    Some((code, description))
}
fn decode(r: PgRow) -> Result<Space, sqlx::Error> {
    let space = Space {
        id: r.try_get("id")?,
        code: r.try_get("code")?,
        description: r.try_get("description")?,
        revision: r.try_get("operation_id")?,
        created: Attribution {
            actor_id: r.try_get("actor")?,
            at_unix_micros: r.try_get("micros")?,
        },
        frozen: false,
        frozen_for_projects: false,
        frozen_for_objects: false,
    };
    space
        .validate_identity()
        .map_err(|_| sqlx::Error::Protocol("invalid space identity".into()))?;
    Ok(space)
}

pub async fn list(
    c: &mut PgConnection,
    actor: &str,
    id: Option<&str>,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<Space>, sqlx::Error> {
    sqlx::query("SELECT s.*,(extract(epoch FROM created_at)*1000000)::bigint AS micros FROM openmis_research.space s
 WHERE EXISTS(SELECT FROM openmis_research.administrator WHERE identity_id=$1) AND ($2::text IS NULL OR id=$2) AND ($3::text IS NULL OR id>$3) ORDER BY id LIMIT $4")
 .bind(actor).bind(id).bind(after).bind(i64::from(limit)).fetch_all(c).await?.into_iter().map(decode).collect()
}
pub async fn by_operation(c: &mut PgConnection, id: &str) -> Result<Option<Space>, sqlx::Error> {
    sqlx::query("SELECT s.*,(extract(epoch FROM created_at)*1000000)::bigint AS micros FROM openmis_research.space s WHERE operation_id=$1").bind(id).fetch_optional(c).await?.map(decode).transpose()
}
pub async fn authorized(c: &mut PgConnection, id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT FROM openmis_research.administrator JOIN openmis_research.enrollment USING(identity_id) WHERE identity_id=$1 AND writer_role=current_user)").bind(id).fetch_one(c).await
}
pub async fn create(
    c: &mut PgConnection,
    actor: &str,
    op: &str,
    code: &str,
    description: Option<&str>,
) -> Result<Space, sqlx::Error> {
    let row=sqlx::query("INSERT INTO openmis_research.space(id,code,description,actor,operation_id) SELECT $1,$1,$2,$3,$4 WHERE EXISTS(SELECT FROM openmis_research.administrator JOIN openmis_research.enrollment USING(identity_id) WHERE identity_id=$3 AND writer_role=current_user)
 RETURNING *,(extract(epoch FROM created_at)*1000000)::bigint AS micros").bind(code).bind(description).bind(actor).bind(op).fetch_one(c).await?;
    decode(row)
}
