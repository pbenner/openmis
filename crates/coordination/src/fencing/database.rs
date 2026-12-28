use super::{FenceError, identifier, quote_identifier};
use sqlx::{ConnectOptions, Connection, PgConnection, Row, postgres::PgConnectOptions};
use std::{collections::BTreeSet, fmt, time::Duration};

#[derive(Clone)]
pub struct DatabaseFenceSettings {
    pub resource: String,
    pub database_url: String,
    pub database: String,
    pub system_identifier: String,
    pub operator_role: String,
    pub retired_roles: Vec<String>,
    pub recovery_role: String,
    pub timeout_seconds: u32,
}
impl fmt::Debug for DatabaseFenceSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseFenceSettings")
            .field("resource", &self.resource)
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
/// Not deserializable or constructible from operator assertions/remote API input.
#[derive(Debug)]
pub struct DatabaseFenceProof {
    pub(super) resource: String,
    pub(super) database: String,
    pub(super) system_identifier: String,
    pub(super) retired_roles: Vec<String>,
    pub(super) recovery_role: String,
    prepared: Vec<String>,
}
impl DatabaseFenceProof {
    pub fn resource(&self) -> &str {
        &self.resource
    }
    pub fn prepared_ids(&self) -> &[String] {
        &self.prepared
    }
    pub fn database(&self) -> &str {
        &self.database
    }
    pub fn system_identifier(&self) -> &str {
        &self.system_identifier
    }
    pub fn retired_roles(&self) -> &[String] {
        &self.retired_roles
    }
    pub fn recovery_role(&self) -> &str {
        &self.recovery_role
    }
}
async fn prepared(
    connection: &mut PgConnection,
    roles: &[String],
) -> Result<BTreeSet<(String, String, String)>, FenceError> {
    let rows = sqlx::query("SELECT gid,owner::text,transaction::text AS xid FROM pg_prepared_xacts WHERE database=current_database() AND owner=ANY($1) ORDER BY gid")
        .bind(roles).fetch_all(connection).await.map_err(|_| FenceError::Unavailable)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get("gid"), row.get("owner"), row.get("xid")))
        .collect())
}
async fn execute(connection: &mut PgConnection, command: String) -> Result<(), FenceError> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(command))
        .execute(connection)
        .await
        .map_err(|_| FenceError::Unavailable)?;
    Ok(())
}

/// Must run while the installation controller holds its serialization lock and
/// admission is blocked. NOLOGIN is committed before terminating existing sessions.
/// Never resolves, rolls back, deletes or replaces any prepared transaction.
pub async fn fence_database(
    settings: DatabaseFenceSettings,
) -> Result<DatabaseFenceProof, FenceError> {
    if settings.resource.is_empty()
        || settings.resource.len() > 128
        || settings.database.is_empty()
        || settings.database.len() > 63
        || settings.system_identifier.is_empty()
        || !identifier(&settings.operator_role)
        || !identifier(&settings.recovery_role)
        || settings.retired_roles.is_empty()
        || settings.retired_roles.len() > 256
        || settings.retired_roles.iter().any(|role| !identifier(role))
        || settings.retired_roles.iter().collect::<BTreeSet<_>>().len()
            != settings.retired_roles.len()
        || !(1..=60).contains(&settings.timeout_seconds)
    {
        return Err(FenceError::Invalid);
    }
    if settings.retired_roles.contains(&settings.operator_role)
        || settings.retired_roles.contains(&settings.recovery_role)
        || settings.operator_role == settings.recovery_role
    {
        return Err(FenceError::UnsafePrincipal);
    }
    let endpoint = url::Url::parse(&settings.database_url).map_err(|_| FenceError::Invalid)?;
    if !matches!(endpoint.scheme(), "postgres" | "postgresql")
        || endpoint.username().is_empty()
        || (endpoint.host().is_none()
            && !endpoint
                .query_pairs()
                .any(|(k, v)| k == "host" && !v.is_empty()))
    {
        return Err(FenceError::Invalid);
    }
    let options: PgConnectOptions = settings
        .database_url
        .parse()
        .map_err(|_| FenceError::Invalid)?;
    if options.get_database() != Some(settings.database.as_str())
        || options.get_username() != settings.operator_role
    {
        return Err(FenceError::WrongIdentity);
    }
    let options = options
        .disable_statement_logging()
        .application_name("openmis-installation-fencer")
        .options([(
            "statement_timeout",
            (settings.timeout_seconds * 1000).to_string(),
        )]);
    let mut connection = tokio::time::timeout(
        Duration::from_secs(u64::from(settings.timeout_seconds)),
        PgConnection::connect_with(&options),
    )
    .await
    .map_err(|_| FenceError::Unavailable)?
    .map_err(|_| FenceError::Unavailable)?;
    let identity = sqlx::query("SELECT current_database() AS database,current_user AS role,session_user AS session_role,r.rolsuper FROM pg_roles r WHERE r.rolname=current_user")
        .fetch_one(&mut connection).await.map_err(|_|FenceError::Unavailable)?;
    if identity.get::<String, _>("database") != settings.database
        || identity.get::<String, _>("role") != settings.operator_role
        || identity.get::<String, _>("session_role") != settings.operator_role
    {
        return Err(FenceError::WrongIdentity);
    }
    // This first controller profile is an explicit DBA installation tool. Its
    // credential must never reach normal API/worker/recovery processes.
    if !identity.get::<bool, _>("rolsuper") {
        return Err(FenceError::UnsafePrincipal);
    }
    let cluster: String =
        sqlx::query_scalar("SELECT system_identifier::text FROM pg_control_system()")
            .fetch_one(&mut connection)
            .await
            .map_err(|_| FenceError::Unavailable)?;
    if cluster != settings.system_identifier {
        return Err(FenceError::WrongIdentity);
    }
    let mut checked_roles = settings.retired_roles.clone();
    checked_roles.push(settings.recovery_role.clone());
    let rows=sqlx::query("SELECT rolname,rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls AS powerful,rolinherit,rolcanlogin FROM pg_roles WHERE rolname=ANY($1)")
        .bind(&checked_roles).fetch_all(&mut connection).await.map_err(|_|FenceError::Unavailable)?;
    if rows.len() != checked_roles.len()
        || rows.iter().any(|row| {
            row.get::<bool, _>("powerful")
                || (row.get::<String, _>("rolname") == settings.recovery_role
                    && (row.get::<bool, _>("rolinherit") || !row.get::<bool, _>("rolcanlogin")))
        })
    {
        return Err(FenceError::UnsafePrincipal);
    }
    let unsafe_paths:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles worker,pg_roles target WHERE worker.rolname=ANY($1) AND pg_has_role(worker.oid,target.oid,'MEMBER') AND (target.rolsuper OR target.rolcreatedb OR target.rolcreaterole OR target.rolreplication OR target.rolbypassrls OR target.rolname=$2 OR target.oid IN (SELECT datdba FROM pg_database WHERE datname=current_database()) OR target.oid IN (SELECT nspowner FROM pg_namespace WHERE left(nspname,3)<>'pg_' AND nspname<>'information_schema'))) OR EXISTS(SELECT 1 FROM pg_auth_members m JOIN pg_roles r ON r.oid=m.member WHERE r.rolname=ANY($1) AND m.admin_option)")
        .bind(&settings.retired_roles).bind(&settings.recovery_role).fetch_one(&mut connection).await.map_err(|_|FenceError::Unavailable)?;
    if unsafe_paths {
        return Err(FenceError::UnsafePrincipal);
    }
    let unaccounted:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles login,pg_roles retired WHERE retired.rolname=ANY($1) AND login.rolcanlogin AND NOT login.rolsuper AND login.rolname<>$2 AND NOT login.rolname=ANY($1) AND pg_has_role(login.oid,retired.oid,'MEMBER'))")
        .bind(&settings.retired_roles).bind(&settings.recovery_role).fetch_one(&mut connection).await.map_err(|_|FenceError::Unavailable)?;
    if unaccounted {
        return Err(FenceError::UnaccountedRole);
    }
    let before = prepared(&mut connection, &settings.retired_roles).await?;
    for (_, owner, _) in &before {
        let allowed: bool = sqlx::query_scalar("SELECT pg_has_role($1::name,$2::name,'SET')")
            .bind(&settings.recovery_role)
            .bind(owner)
            .fetch_one(&mut connection)
            .await
            .map_err(|_| FenceError::Unavailable)?;
        if !allowed {
            return Err(FenceError::UnsafePrincipal);
        }
    }
    let mut tx = connection
        .begin()
        .await
        .map_err(|_| FenceError::Unavailable)?;
    for role in &settings.retired_roles {
        execute(
            &mut tx,
            format!("ALTER ROLE {} NOLOGIN", quote_identifier(role)),
        )
        .await?;
    }
    let edges=sqlx::query("SELECT parent.rolname AS parent,member.rolname AS member,grantor.rolname AS grantor FROM pg_auth_members m JOIN pg_roles parent ON parent.oid=m.roleid JOIN pg_roles member ON member.oid=m.member JOIN pg_roles grantor ON grantor.oid=m.grantor WHERE member.rolname=ANY($1) OR (parent.rolname=ANY($1) AND member.rolname<>$2)")
        .bind(&settings.retired_roles).bind(&settings.recovery_role).fetch_all(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
    for row in edges {
        execute(
            &mut tx,
            format!(
                "REVOKE {} FROM {} GRANTED BY {} CASCADE",
                quote_identifier(row.get("parent")),
                quote_identifier(row.get("member")),
                quote_identifier(row.get("grantor"))
            ),
        )
        .await?;
    }
    tx.commit().await.map_err(|_| FenceError::Unavailable)?;
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(u64::from(settings.timeout_seconds));
    loop {
        let pids: Vec<i32> = sqlx::query_scalar(
            "SELECT pid FROM pg_stat_activity WHERE usename=ANY($1) AND pid<>pg_backend_pid()",
        )
        .bind(&settings.retired_roles)
        .fetch_all(&mut connection)
        .await
        .map_err(|_| FenceError::Unavailable)?;
        if pids.is_empty() {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(FenceError::SessionsRemain);
        }
        for pid in pids {
            let _signalled: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1)")
                .bind(pid)
                .fetch_one(&mut connection)
                .await
                .map_err(|_| FenceError::Unavailable)?;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let remaining:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles WHERE rolname=ANY($1) AND rolcanlogin) OR EXISTS(SELECT 1 FROM pg_auth_members m JOIN pg_roles parent ON parent.oid=m.roleid JOIN pg_roles member ON member.oid=m.member WHERE member.rolname=ANY($1) OR (parent.rolname=ANY($1) AND member.rolname<>$2))")
        .bind(&settings.retired_roles).bind(&settings.recovery_role).fetch_one(&mut connection).await.map_err(|_|FenceError::Unavailable)?;
    if remaining {
        return Err(FenceError::UnaccountedRole);
    }
    let after = prepared(&mut connection, &settings.retired_roles).await?;
    if before != after {
        return Err(FenceError::PreparedChanged);
    }
    connection
        .close()
        .await
        .map_err(|_| FenceError::Unavailable)?;
    Ok(DatabaseFenceProof {
        resource: settings.resource,
        database: settings.database,
        system_identifier: settings.system_identifier,
        retired_roles: settings.retired_roles,
        recovery_role: settings.recovery_role,
        prepared: after.into_iter().map(|(gid, _, _)| gid).collect(),
    })
}
