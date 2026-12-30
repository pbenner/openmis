use super::*;
use crate::openbis_7_0::mutations::database_error;
use serde_json::json;
use sqlx::{PgConnection, Row};

/// Coordinator/adapter input only. Public routes must supply authorization and
/// an ACCESS_RESOURCE publication permit around this transaction-local read.
pub async fn get_in(
    c: &mut PgConnection,
    kind: AccessKind,
    id: &str,
) -> Result<Option<AccessRecord>, MutationError> {
    let row=match kind {
        AccessKind::Identity=>sqlx::query("SELECT id::text AS id,md5(jsonb_build_array(user_id,first_name,last_name,email,is_active,expiry_timestamp,meta_data)::text) AS revision,jsonb_build_object('user_name',user_id,'display_name',concat_ws(' ',first_name,last_name),'active',is_active,'email',email) AS value FROM persons WHERE id::text=$1").bind(id).fetch_optional(c).await,
        AccessKind::Group=>sqlx::query("SELECT code AS id,md5((to_jsonb(g)||jsonb_build_object('xmin',xmin::text))::text) AS revision,jsonb_strip_nulls(jsonb_build_object('code',code,'description',description)) AS value FROM authorization_groups g WHERE code=$1").bind(id).fetch_optional(c).await,
        AccessKind::Membership=>sqlx::query("SELECT a.ag_id::text||':'||a.pers_id::text AS id,md5(jsonb_build_array(a.ag_id,a.pers_id,a.xmin::text)::text) AS revision,jsonb_build_object('group_id',g.code,'identity_id',a.pers_id::text) AS value FROM authorization_group_persons a JOIN authorization_groups g ON g.id=a.ag_id WHERE a.ag_id::text||':'||a.pers_id::text=$1").bind(id).fetch_optional(c).await,
        AccessKind::Grant=>sqlx::query("SELECT r.id::text AS id,md5((to_jsonb(r)||jsonb_build_object('xmin',r.xmin::text))::text) AS revision,jsonb_build_object('subject',CASE WHEN r.pers_id_grantee IS NOT NULL THEN jsonb_build_object('kind','identity','id',r.pers_id_grantee::text) ELSE jsonb_build_object('kind','group','id',g.code) END,'role',r.role_code,'scope',CASE WHEN r.space_id IS NOT NULL THEN jsonb_build_object('kind','space','entity_id',s.code) WHEN r.project_id IS NOT NULL THEN jsonb_build_object('kind','project','entity_id',p.perm_id) ELSE jsonb_build_object('kind','instance') END) AS value FROM role_assignments r LEFT JOIN authorization_groups g ON g.id=r.ag_id_grantee LEFT JOIN spaces s ON s.id=r.space_id LEFT JOIN projects p ON p.id=r.project_id WHERE r.id::text=$1").bind(id).fetch_optional(c).await,
    }.map_err(database_error)?;
    Ok(row.map(|r| {
        let id: String = r.get("id");
        let revision: String = r.get("revision");
        let mut value: Value = r.get("value");
        value["id"] = json!(id);
        value["revision"] = json!(revision);
        AccessRecord {
            kind,
            id,
            revision,
            value,
        }
    }))
}
pub(super) async fn subject(
    c: &mut PgConnection,
    input: &AccessSubject,
) -> Result<(Option<i64>, Option<i64>), MutationError> {
    let found: Option<i64> = match input {
        AccessSubject::Identity(id) => {
            sqlx::query_scalar("SELECT id FROM persons WHERE id=$1")
                .bind(key(id)?)
                .fetch_optional(c)
                .await
        }
        AccessSubject::Group(id) => {
            sqlx::query_scalar("SELECT id FROM authorization_groups WHERE code=$1")
                .bind(id)
                .fetch_optional(c)
                .await
        }
    }
    .map_err(database_error)?;
    let found = found.ok_or(MutationError::NotFound)?;
    Ok(match input {
        AccessSubject::Identity(_) => (Some(found), None),
        AccessSubject::Group(_) => (None, Some(found)),
    })
}
pub(super) async fn scope(
    c: &mut PgConnection,
    input: &AccessScope,
) -> Result<(Option<i64>, Option<i64>), MutationError> {
    match input {
        AccessScope::Instance => Ok((None, None)),
        AccessScope::Space(code) => Ok((
            Some(
                sqlx::query_scalar("SELECT id FROM spaces WHERE code=$1")
                    .bind(code)
                    .fetch_optional(c)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?,
            ),
            None,
        )),
        AccessScope::Project(id) => {
            let (space, project): (i64, i64) =
                sqlx::query_as("SELECT space_id,id FROM projects WHERE perm_id=$1")
                    .bind(id)
                    .fetch_optional(c)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?;
            Ok((Some(space), Some(project)))
        }
    }
}
