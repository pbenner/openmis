//! Explicit control-only connections. Startup never migrates an arbitrary database.

use sqlx::{
    ConnectOptions, Connection, PgConnection, PgPool, Row, SqlSafeStr,
    migrate::{Migration, MigrationType, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{fmt, str::FromStr, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlError {
    InvalidSettings,
    DatabaseUnavailable,
    WrongDatabase,
    WrongPrincipal,
    UnsafePrivileges,
    WrongOwner,
    UnexpectedObjects,
    MissingIdentity,
    UnsupportedSchema,
    MigrationFailed,
    Conflict,
}
impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Control store: {self:?}")
    }
}
impl std::error::Error for ControlError {}

#[derive(Clone)]
pub struct DatabaseConfig {
    pub(crate) options: PgConnectOptions,
    database: String,
    role: String,
    max_connections: u32,
}
impl fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseConfig")
            .field("database", &self.database)
            .field("role", &self.role)
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
impl DatabaseConfig {
    pub fn new(
        url: String,
        database: String,
        role: String,
        max_connections: u32,
    ) -> Result<Self, ControlError> {
        let endpoint = url::Url::parse(&url).map_err(|_| ControlError::InvalidSettings)?;
        if !["postgres", "postgresql"].contains(&endpoint.scheme())
            || (endpoint.host_str().is_none()
                && !endpoint
                    .query_pairs()
                    .any(|(key, value)| key == "host" && !value.is_empty()))
            || (endpoint.username().is_empty()
                && !endpoint
                    .query_pairs()
                    .any(|(key, value)| key == "user" && !value.is_empty()))
        {
            return Err(ControlError::InvalidSettings);
        }
        // The control store contains private session/challenge state. Do not rely
        // on a caller's tracing filter to keep SQL parameters out of logs.
        let options = PgConnectOptions::from_str(&url)
            .map_err(|_| ControlError::InvalidSettings)?
            .disable_statement_logging();
        if database.is_empty()
            || role.is_empty()
            || database.len() > 63
            || role.len() > 63
            || max_connections == 0
            || options.get_database() != Some(database.as_str())
            || options.get_username() != role
        {
            return Err(ControlError::InvalidSettings);
        }
        Ok(Self {
            options,
            database,
            role,
            max_connections,
        })
    }
    pub fn expected_role(&self) -> &str {
        &self.role
    }
}

async fn identity(
    connection: &mut PgConnection,
    config: &DatabaseConfig,
    migration: bool,
) -> Result<(), ControlError> {
    let row = sqlx::query("SELECT current_database() AS database, current_user AS role, session_user AS session_role, r.rolsuper, r.rolcreatedb, r.rolcreaterole, r.rolreplication, r.rolbypassrls, pg_get_userbyid(d.datdba) AS owner FROM pg_roles r JOIN pg_database d ON d.datname=current_database() WHERE r.rolname=current_user")
        .fetch_one(&mut *connection).await.map_err(|_| ControlError::DatabaseUnavailable)?;
    if row.get::<String, _>("database") != config.database {
        return Err(ControlError::WrongDatabase);
    }
    if row.get::<String, _>("role") != config.role
        || row.get::<String, _>("session_role") != config.role
    {
        return Err(ControlError::WrongPrincipal);
    }
    for privilege in [
        "rolsuper",
        "rolcreatedb",
        "rolcreaterole",
        "rolreplication",
        "rolbypassrls",
    ] {
        if row.get::<bool, _>(privilege) {
            return Err(ControlError::UnsafePrivileges);
        }
    }
    let owner = row.get::<String, _>("owner");
    if migration != (owner == config.role) {
        return Err(ControlError::WrongOwner);
    }
    // Reject every non-control relation, including renamed legacy databases. No DDL yet.
    let unexpected: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema','openmis_control') AND n.nspname NOT LIKE 'pg_toast%' AND n.nspname NOT LIKE 'pg_temp_%')")
        .fetch_one(&mut *connection).await.map_err(|_| ControlError::DatabaseUnavailable)?;
    if unexpected {
        return Err(ControlError::UnexpectedObjects);
    }
    let foreign_code: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname='public') OR EXISTS (SELECT 1 FROM pg_type t JOIN pg_namespace n ON n.oid=t.typnamespace WHERE n.nspname='public')")
        .fetch_one(&mut *connection).await.map_err(|_| ControlError::DatabaseUnavailable)?;
    if foreign_code {
        return Err(ControlError::UnexpectedObjects);
    }
    let foreign_schema: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname NOT IN ('public','pg_catalog','information_schema','openmis_control') AND nspname NOT LIKE 'pg_toast%' AND nspname NOT LIKE 'pg_temp_%')")
        .fetch_one(&mut *connection).await.map_err(|_| ControlError::DatabaseUnavailable)?;
    if foreign_schema {
        return Err(ControlError::UnexpectedObjects);
    }
    Ok(())
}

async fn existing_identity(
    connection: &mut PgConnection,
    config: &DatabaseConfig,
    required: bool,
) -> Result<Option<String>, ControlError> {
    let present: bool =
        sqlx::query_scalar("SELECT to_regclass('openmis_control.identity') IS NOT NULL")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
    if !present {
        if required {
            return Err(ControlError::MissingIdentity);
        }
        let foreign: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='openmis_control' AND c.relname NOT IN ('_sqlx_migrations','_sqlx_migrations_pkey'))")
            .fetch_one(&mut *connection).await.map_err(|_| ControlError::DatabaseUnavailable)?;
        if foreign {
            return Err(ControlError::UnexpectedObjects);
        }
        return Ok(None);
    }
    let rows = sqlx::query("SELECT format, database_name::text, migration_role::text, runtime_role::text FROM openmis_control.identity")
        .fetch_all(&mut *connection).await.map_err(|_| ControlError::MissingIdentity)?;
    if rows.len() != 1
        || rows[0].get::<String, _>("format") != "openmis.control/1"
        || rows[0].get::<String, _>("database_name") != config.database
    {
        return Err(ControlError::UnsupportedSchema);
    }
    let migrator: String = rows[0].get("migration_role");
    let runtime: Option<String> = rows[0].get("runtime_role");
    if (required && runtime.as_deref() != Some(config.role.as_str()))
        || (!required && migrator != config.role)
    {
        return Err(ControlError::WrongPrincipal);
    }
    if required {
        let rows = sqlx::query("SELECT version, checksum, success FROM openmis_control._sqlx_migrations ORDER BY version")
            .fetch_all(&mut *connection).await.map_err(|_| ControlError::UnsupportedSchema)?;
        let expected = migrations();
        if rows.len() != expected.iter().count() {
            return Err(ControlError::UnsupportedSchema);
        }
        for (row, migration) in rows.iter().zip(expected.iter()) {
            if row.get::<i64, _>("version") != migration.version
                || !row.get::<bool, _>("success")
                || row.get::<Vec<u8>, _>("checksum").as_slice() != migration.checksum.as_ref()
            {
                return Err(ControlError::UnsupportedSchema);
            }
        }
    }
    Ok(runtime)
}

fn migrations() -> Migrator {
    Migrator::with_migrations(vec![
        Migration::new(
            1,
            "control identity and installation".into(),
            MigrationType::Simple,
            include_str!("../migrations/0001_control.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            2,
            "authentication sessions and login challenges".into(),
            MigrationType::Simple,
            include_str!("../migrations/0002_sessions.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            3,
            "authenticated provider subject binding".into(),
            MigrationType::Simple,
            include_str!("../migrations/0003_session_identity_binding.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            4,
            "durable operation identities and receipts".into(),
            MigrationType::Simple,
            include_str!("../migrations/0004_operations.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            5,
            "prepared participants and immutable decisions".into(),
            MigrationType::Simple,
            include_str!("../migrations/0005_participants_decisions.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            6,
            "explicit terminal outcome constraints".into(),
            MigrationType::Simple,
            include_str!("../migrations/0006_outcome_constraints.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            7,
            "verified writer generation retirement".into(),
            MigrationType::Simple,
            include_str!("../migrations/0007_fencing.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            8,
            "durable storage identities and path reservations".into(),
            MigrationType::Simple,
            include_str!("../migrations/0008_storage.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            9,
            "coordinated operation resource ownership".into(),
            MigrationType::Simple,
            include_str!("../migrations/0009_coordinator.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            10,
            "read versions and atomic publication".into(),
            MigrationType::Simple,
            include_str!("../migrations/0010_publication.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            11,
            "durable admission jobs and fenced claims".into(),
            MigrationType::Simple,
            include_str!("../migrations/0011_jobs.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            12,
            "operation cancellation and cursors".into(),
            MigrationType::Simple,
            include_str!("../migrations/0012_operation_api.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            13,
            "durable application family handover".into(),
            MigrationType::Simple,
            include_str!("../migrations/0013_handover.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            14,
            "opaque canonical read cursors".into(),
            MigrationType::Simple,
            include_str!("../migrations/0014_read_cursors.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            15,
            "durable queued request receipts".into(),
            MigrationType::Simple,
            include_str!("../migrations/0015_queued_receipts.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            16,
            "immutable receipt authorization evidence".into(),
            MigrationType::Simple,
            include_str!("../migrations/0016_receipt_authorization.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            17,
            "atomic public management receipts".into(),
            MigrationType::Simple,
            include_str!("../migrations/0017_management.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            18,
            "persistent logical file references".into(),
            MigrationType::Simple,
            include_str!("../migrations/0018_file_references.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            19,
            "immutable supplied catalog and source authority snapshots".into(),
            MigrationType::Simple,
            include_str!("../migrations/0019_metadata_governance.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            20,
            "immutable workflow revisions and atomic control receipts".into(),
            MigrationType::Simple,
            include_str!("../migrations/0020_processes.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            21,
            "guard workflow head references and monotonic revisions".into(),
            MigrationType::Simple,
            include_str!("../migrations/0021_process_heads.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            22,
            "source ownership and inactive proposal audit revisions".into(),
            MigrationType::Simple,
            include_str!("../migrations/0022_metadata_proposals.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            23,
            "immutable source review checks and durable receipts".into(),
            MigrationType::Simple,
            include_str!("../migrations/0023_proposal_review_checks.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            24,
            "model previews".into(),
            MigrationType::Simple,
            include_str!("../migrations/0024_model_previews.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            25,
            "atomic metadata activation provenance".into(),
            MigrationType::Simple,
            include_str!("../migrations/0025_model_activation.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            26,
            "bounded catalog and application read projections".into(),
            MigrationType::Simple,
            include_str!("../migrations/0026_model_read_projection.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            27,
            "immutable process submission provenance".into(),
            MigrationType::Simple,
            include_str!("../migrations/0027_process_context.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            28,
            "fenced derived search and completed publication queue".into(),
            MigrationType::Simple,
            include_str!("../migrations/0028_search.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            29,
            "control-only file annotations and named snapshot manifests".into(),
            MigrationType::Simple,
            include_str!("../migrations/0029_file_extensions.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            30,
            "immutable snapshot group retirement".into(),
            MigrationType::Simple,
            include_str!("../migrations/0030_snapshot_deletions.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            31,
            "immutable transfer manifests and durable progress".into(),
            MigrationType::Simple,
            include_str!("../migrations/0031_transfers.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            32,
            "retained transfer publication identities".into(),
            MigrationType::Simple,
            include_str!("../migrations/0032_transfer_publication.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            33,
            "private transfer result verification intent".into(),
            MigrationType::Simple,
            include_str!("../migrations/0033_transfer_result_intent.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            34,
            "mutable file object identities".into(),
            MigrationType::Simple,
            include_str!("../migrations/0034_file_identities.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            35,
            "transfer cancellation and expiry intent".into(),
            MigrationType::Simple,
            include_str!("../migrations/0035_transfer_stopping.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            36,
            "transfer staging cleanup lookup".into(),
            MigrationType::Simple,
            include_str!("../migrations/0036_transfer_staging_lookup.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            37,
            "captured file version lookup".into(),
            MigrationType::Simple,
            include_str!("../migrations/0037_snapshot_version_lookup.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            38,
            "mutable file recovery input".into(),
            MigrationType::Simple,
            include_str!("../migrations/0038_file_mutation_intent.sql").into_sql_str(),
            false,
        ),
        Migration::new(
            39,
            "search field publication revisions".into(),
            MigrationType::Simple,
            include_str!("../migrations/0039_search_field_revisions.sql").into_sql_str(),
            false,
        ),
    ])
}

/// Explicit operator initialization, using a distinct database-owner credential.
/// Runtime connections never call this method or carry migration credentials.
pub async fn initialize(config: &DatabaseConfig, runtime_role: &str) -> Result<(), ControlError> {
    if runtime_role.is_empty() || runtime_role.len() > 63 || runtime_role == config.role {
        return Err(ControlError::InvalidSettings);
    }
    let mut connection = PgConnection::connect_with(&config.options)
        .await
        .map_err(|_| ControlError::DatabaseUnavailable)?;
    identity(&mut connection, config, true).await?;
    let old_runtime = existing_identity(&mut connection, config, false).await?;
    if old_runtime.is_some_and(|r| r != runtime_role) {
        return Err(ControlError::WrongPrincipal);
    }
    let role = sqlx::query("SELECT rolcanlogin AND NOT (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls) AS safe, pg_has_role(oid, current_user, 'MEMBER') AS inherits_owner FROM pg_roles WHERE rolname=$1")
        .bind(runtime_role).fetch_optional(&mut connection).await.map_err(|_| ControlError::DatabaseUnavailable)?
        .ok_or(ControlError::WrongPrincipal)?;
    if !role.get::<bool, _>("safe") || role.get::<bool, _>("inherits_owner") {
        return Err(ControlError::UnsafePrivileges);
    }
    let mut migrator = migrations();
    // Fixed from the very first migration; never rename an existing migration ledger.
    migrator.dangerous_set_table_name("openmis_control._sqlx_migrations");
    migrator.create_schema("openmis_control");
    migrator
        .run(&mut connection)
        .await
        .map_err(|_| ControlError::MigrationFailed)?;
    let mut tx = connection
        .begin()
        .await
        .map_err(|_| ControlError::DatabaseUnavailable)?;
    sqlx::query("SELECT singleton FROM openmis_control.identity FOR UPDATE")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ControlError::MissingIdentity)?;
    let recorded: Option<String> =
        sqlx::query_scalar("SELECT runtime_role::text FROM openmis_control.identity")
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| ControlError::MissingIdentity)?;
    if recorded.is_some_and(|r| r != runtime_role) {
        return Err(ControlError::WrongPrincipal);
    }
    sqlx::query("SELECT set_config('openmis.runtime_role', $1, true)")
        .bind(runtime_role)
        .execute(&mut *tx)
        .await
        .map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT USAGE ON SCHEMA openmis_control TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT ON openmis_control.identity, openmis_control._sqlx_migrations TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON openmis_control.installation, openmis_control.session, openmis_control.login_challenge TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.participant TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT ON openmis_control.decision TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.decision FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.participant FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.operation TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.operation FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('ALTER DEFAULT PRIVILEGES IN SCHEMA openmis_control GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO %I', current_setting('openmis.runtime_role')); EXECUTE format('ALTER DEFAULT PRIVILEGES IN SCHEMA openmis_control GRANT USAGE ON SEQUENCES TO %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.handover, openmis_control.derived_search_generation TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT ON openmis_control.handover_note TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT USAGE ON SEQUENCE openmis_control.handover_note_id_seq TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.handover, openmis_control.derived_search_generation FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.handover_note FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::query("UPDATE openmis_control.identity SET runtime_role=$1")
        .bind(runtime_role)
        .execute(&mut *tx)
        .await
        .map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.writer_fence TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.writer_fence FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.storage_binding, openmis_control.storage_intent, openmis_control.storage_stage_claim TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.storage_binding, openmis_control.storage_intent, openmis_control.storage_stage_claim FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.storage_claim TO %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.resource_write TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE ON openmis_control.resource_write, openmis_control.storage_claim FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.publication_version TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.publication_version FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.publication_barrier TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE ON openmis_control.publication_barrier FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.job TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.job FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_|ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.operation_cursor TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE ON openmis_control.operation_cursor FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_|ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.read_cursor TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE ON openmis_control.read_cursor FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_|ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.compatibility_report TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.compatibility_report FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.file_reference TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.file_reference FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.catalog_authority, openmis_control.catalog_manifest, openmis_control.catalog_release TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.catalog_authority, openmis_control.catalog_manifest, openmis_control.catalog_release FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.process TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.process FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT ON openmis_control.process_revision TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.process_revision FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.schema_proposal TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.schema_proposal FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT ON openmis_control.catalog_definition_owner, openmis_control.schema_proposal_revision TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.catalog_definition_owner, openmis_control.schema_proposal_revision FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.model_preview TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.model_preview FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT ON openmis_control.model_scope TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE INSERT, UPDATE, DELETE ON openmis_control.model_scope FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_|ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.model_activation_intent, openmis_control.model_activation_result, openmis_control.model_application TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.model_activation_intent, openmis_control.model_activation_result, openmis_control.model_application FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT INSERT, UPDATE ON openmis_control.model_scope TO %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.process_submission_intent, openmis_control.process_submission, openmis_control.operation_validation_error TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.process_submission_intent, openmis_control.process_submission, openmis_control.operation_validation_error FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.transfer TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.transfer FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT ON openmis_control.transfer_chunk, openmis_control.transfer_verification TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.transfer_chunk, openmis_control.transfer_verification FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.transfer_publication TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.transfer_publication FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.transfer_result_intent TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.transfer_result_intent FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.file_mutation_intent TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.file_mutation_intent FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.transfer_stop_intent TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.transfer_stop_intent FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.file_identity, openmis_control.file_object_alias, openmis_control.file_identity_intent TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.file_identity, openmis_control.file_object_alias, openmis_control.file_identity_intent FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON openmis_control.file_identity_head TO %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT ON openmis_control.file_extension_intent, openmis_control.file_annotation_event, openmis_control.file_snapshot, openmis_control.file_snapshot_deletion TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE UPDATE, DELETE ON openmis_control.file_extension_intent, openmis_control.file_annotation_event, openmis_control.file_snapshot, openmis_control.file_snapshot_deletion FROM %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.file_annotation_head TO %I', current_setting('openmis.runtime_role')); EXECUTE format('REVOKE DELETE ON openmis_control.file_annotation_head FROM %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON openmis_control.search_projection_state, openmis_control.search_record, openmis_control.search_field TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, DELETE ON openmis_control.search_pending TO %I', current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT, INSERT, UPDATE ON openmis_control.search_publication_clock, openmis_control.search_field_revision TO %I', current_setting('openmis.runtime_role')); END $$;")
        .execute(&mut *tx).await.map_err(|_| ControlError::MigrationFailed)?;
    tx.commit()
        .await
        .map_err(|_| ControlError::MigrationFailed)?;
    connection
        .close()
        .await
        .map_err(|_| ControlError::DatabaseUnavailable)
}

#[derive(Clone)]
pub struct ControlStore {
    pub(crate) pool: PgPool,
}

/// Sampled pool occupancy. This does not claim to measure acquisition wait time.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct PoolSnapshot {
    pub connections: u32,
    pub idle: usize,
    pub capacity: u32,
}

impl ControlStore {
    pub fn connection_pool_snapshot(&self) -> PoolSnapshot {
        PoolSnapshot {
            connections: self.pool.size(),
            idle: self.pool.num_idle(),
            capacity: self.pool.options().get_max_connections(),
        }
    }

    pub async fn connect(config: DatabaseConfig) -> Result<Self, ControlError> {
        // Fail identity checks once before a pool can retry failed after_connect hooks.
        let mut probe = PgConnection::connect_with(&config.options)
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        identity(&mut probe, &config, false).await?;
        existing_identity(&mut probe, &config, true).await?;
        probe
            .close()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        let expected = config.clone();
        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(move |connection, _| {
                let expected = expected.clone();
                Box::pin(async move {
                    identity(connection, &expected, false)
                        .await
                        .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
                    existing_identity(connection, &expected, true)
                        .await
                        .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
                    Ok(())
                })
            })
            .connect_with(config.options)
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        Ok(Self { pool })
    }
    pub async fn close(&self) {
        self.pool.close().await;
    }
}
