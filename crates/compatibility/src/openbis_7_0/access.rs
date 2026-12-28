//! Read-only native identities, direct/group grants and their actual scope. Table
//! and role names were inventoried from the pinned release's PostgreSQL catalog
//! and bundled roleassignment/Role.java. No first-login registration is performed.
use openmis_domain::authorization::{
    AccessContext, Action, Denial, Grant, Identity, Resource, Role, Scope, authorize_targets,
    valid_grant,
};
use sqlx::{PgConnection, PgPool, Row};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessError {
    Unavailable,
    UnsupportedRole,
    InvalidScope,
}
impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Native access: {self:?}")
    }
}
impl std::error::Error for AccessError {}

#[derive(Debug, Clone)]
pub struct NativeIdentity {
    pub identity: Identity,
    pub display_name: String,
    pub email: Option<String>,
    pub revision: String,
}
#[derive(Clone)]
pub struct AccessDirectory {
    pool: PgPool,
    project_authorization: bool,
}
impl AccessDirectory {
    pub fn new(pool: PgPool, project_authorization: bool) -> Self {
        Self {
            pool,
            project_authorization,
        }
    }
    pub async fn by_name(&self, name: &str) -> Result<Option<NativeIdentity>, AccessError> {
        let row = sqlx::query("SELECT id::text,user_id,first_name,last_name,email,is_active,floor(extract(epoch FROM expiry_timestamp))::bigint AS expiry,md5(jsonb_build_array(user_id,first_name,last_name,email,is_active,expiry_timestamp,meta_data)::text) AS revision FROM persons WHERE user_id=$1")
            .bind(name).fetch_optional(&self.pool).await.map_err(|_| AccessError::Unavailable)?;
        Ok(row.map(|row| NativeIdentity {
            identity: Identity {
                id: row.get("id"),
                user_name: row.get("user_id"),
                active: row.get("is_active"),
                expires_at: row.get("expiry"),
            },
            display_name: [
                row.get::<Option<String>, _>("first_name"),
                row.get::<Option<String>, _>("last_name"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
            email: row.get("email"),
            revision: row.get("revision"),
        }))
    }
    pub async fn current(&self, id: &str) -> Result<Option<AccessContext>, AccessError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| AccessError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| AccessError::Unavailable)?;
        let result = self.current_in(&mut tx, id).await?;
        tx.commit().await.map_err(|_| AccessError::Unavailable)?;
        Ok(result)
    }
    /// A mutation/recovery boundary supplies its own canonical transaction after
    /// acquiring the identity/resource locks. This method never reuses a session's
    /// grants; transaction/ownership fencing remains the coordinator's responsibility.
    pub async fn current_in(
        &self,
        connection: &mut PgConnection,
        id: &str,
    ) -> Result<Option<AccessContext>, AccessError> {
        let row = sqlx::query("SELECT id::text,user_id,is_active,floor(extract(epoch FROM expiry_timestamp))::bigint AS expiry FROM persons WHERE id::text=$1")
            .bind(id).fetch_optional(&mut *connection).await.map_err(|_| AccessError::Unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let identity = Identity {
            id: row.get("id"),
            user_name: row.get("user_id"),
            active: row.get("is_active"),
            expires_at: row.get("expiry"),
        };
        let rows = sqlx::query("SELECT DISTINCT r.role_code,r.space_id::text,r.project_id::text,p.space_id::text AS project_space FROM role_assignments r LEFT JOIN projects p ON p.id=r.project_id WHERE r.pers_id_grantee::text=$1 OR r.ag_id_grantee IN (SELECT ag_id FROM authorization_group_persons WHERE pers_id::text=$1)")
            .bind(id).fetch_all(&mut *connection).await.map_err(|_| AccessError::Unavailable)?;
        let mut grants = Vec::new();
        for row in rows {
            let role = match row.get::<&str, _>("role_code") {
                "DISABLED" => Role::Disabled,
                "ADMIN" => Role::Admin,
                "USER" => Role::User,
                "POWER_USER" => Role::PowerUser,
                "OBSERVER" => Role::Observer,
                "ETL_SERVER" => Role::EtlServer,
                _ => return Err(AccessError::UnsupportedRole),
            };
            let scope = match (
                row.get::<Option<String>, _>("space_id"),
                row.get::<Option<String>, _>("project_id"),
                row.get::<Option<String>, _>("project_space"),
            ) {
                (None, None, _) => Scope::Instance,
                (Some(space), None, _) => Scope::Space(space),
                (None, Some(project), Some(space)) => Scope::Project {
                    space_id: space,
                    project_id: project,
                },
                _ => return Err(AccessError::InvalidScope),
            };
            let grant = Grant { role, scope };
            if !valid_grant(&grant) {
                return Err(AccessError::InvalidScope);
            }
            grants.push(grant);
        }
        Ok(Some(AccessContext {
            identity,
            grants,
            project_authorization: self.project_authorization,
        }))
    }
    pub async fn authorize_in(
        &self,
        connection: &mut PgConnection,
        id: &str,
        targets: &[(Option<&Resource>, Action)],
        now: i64,
    ) -> Result<AccessContext, AccessCheckError> {
        let context = self
            .current_in(connection, id)
            .await
            .map_err(AccessCheckError::Directory)?
            .ok_or(AccessCheckError::Denied(Denial::Unauthenticated))?;
        authorize_targets(&context, targets, now).map_err(AccessCheckError::Denied)?;
        Ok(context)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessCheckError {
    Directory(AccessError),
    Denied(Denial),
}
