//! Read-only connection admission. This checks operational database privileges;
//! it neither creates research identities nor claims native schema compatibility.
use sqlx::{
    ConnectOptions, Connection, PgConnection, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{fmt, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadConnectionError {
    Unavailable,
    IdentityMismatch,
    WritePrivileges,
    InvalidBudget,
}
impl fmt::Display for ReadConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Native reader: {self:?}")
    }
}
impl std::error::Error for ReadConnectionError {}

async fn verify(
    connection: &mut PgConnection,
    database: &str,
    role: &str,
) -> Result<(), ReadConnectionError> {
    let row = sqlx::query("SELECT current_database() AS database, current_user AS role, session_user AS session_role, current_setting('transaction_read_only') AS read_only")
        .fetch_one(&mut *connection).await.map_err(|_| ReadConnectionError::Unavailable)?;
    if row.get::<String, _>("database") != database
        || row.get::<String, _>("role") != role
        || row.get::<String, _>("session_role") != role
        || row.get::<String, _>("read_only") != "on"
    {
        return Err(ReadConnectionError::IdentityMismatch);
    }
    // Include roles that this login could SET ROLE to, not just inherited grants.
    let unsafe_access: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles r WHERE (r.rolname=current_user OR pg_has_role(current_user,r.oid,'MEMBER')) AND (r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls OR EXISTS (SELECT 1 FROM pg_database d WHERE d.datname=current_database() AND (d.datdba=r.oid OR has_database_privilege(r.oid,d.oid,'CREATE'))) OR EXISTS (SELECT 1 FROM pg_namespace n WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_%' AND (n.nspowner=r.oid OR has_schema_privilege(r.oid,n.oid,'CREATE'))) OR EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_%' AND c.relkind IN ('r','p','v','m','f','S') AND (c.relowner=r.oid OR (c.relkind <> 'S' AND has_table_privilege(r.oid,c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER')) OR (c.relkind='S' AND has_sequence_privilege(r.oid,c.oid,'USAGE,UPDATE')))) OR EXISTS (SELECT 1 FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_%' AND (p.proowner=r.oid OR (p.prosecdef AND has_function_privilege(r.oid,p.oid,'EXECUTE'))))))")
        .fetch_one(&mut *connection).await.map_err(|_| ReadConnectionError::Unavailable)?;
    if unsafe_access {
        return Err(ReadConnectionError::WritePrivileges);
    }
    Ok(())
}

pub async fn read_pool(
    options: PgConnectOptions,
    max_connections: u32,
    statement_timeout_seconds: u64,
) -> Result<PgPool, ReadConnectionError> {
    if max_connections == 0
        || max_connections > 1024
        || statement_timeout_seconds == 0
        || statement_timeout_seconds > 3600
    {
        return Err(ReadConnectionError::InvalidBudget);
    }
    let database = options
        .get_database()
        .ok_or(ReadConnectionError::IdentityMismatch)?
        .to_owned();
    let role = options.get_username().to_owned();
    let options = options
        .options([
            ("default_transaction_read_only", "on".to_owned()),
            (
                "statement_timeout",
                (statement_timeout_seconds * 1000).to_string(),
            ),
        ])
        .disable_statement_logging();
    let mut connection = PgConnection::connect_with(&options)
        .await
        .map_err(|_| ReadConnectionError::Unavailable)?;
    verify(&mut connection, &database, &role).await?;
    connection
        .close()
        .await
        .map_err(|_| ReadConnectionError::Unavailable)?;
    PgPoolOptions::new()
        .max_connections(max_connections)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(move |connection, _| {
            let database = database.clone();
            let role = role.clone();
            Box::pin(async move {
                verify(connection, &database, &role)
                    .await
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))
            })
        })
        .connect_with(options)
        .await
        .map_err(|_| ReadConnectionError::Unavailable)
}
