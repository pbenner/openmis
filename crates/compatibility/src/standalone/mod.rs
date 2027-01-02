//! OpenMIS-owned research schema. Never apply this baseline to native data.
pub mod access;
pub mod spaces;
use serde_json::Value;
use sqlx::{
    Connection, PgConnection, Row, SqlSafeStr,
    migrate::{Migration, MigrationType, Migrator},
};

fn migrations() -> Migrator {
    let mut m = Migrator::with_migrations(vec![Migration::new(
        1,
        "standalone research".into(),
        MigrationType::Simple,
        include_str!("migrations/0001_research.sql").into_sql_str(),
        false,
    )]);
    m.dangerous_set_table_name("openmis_research._sqlx_migrations");
    m.create_schema("openmis_research");
    m
}

pub async fn initialize(
    c: &mut PgConnection,
    binding: &Value,
    reader: &str,
) -> Result<(), sqlx::Error> {
    let clean:bool=sqlx::query_scalar("SELECT current_user=session_user AND pg_get_userbyid(datdba)=current_user AND NOT EXISTS(SELECT FROM pg_namespace WHERE nspname NOT IN ('pg_catalog','public','information_schema') AND nspname NOT LIKE 'pg_%') AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='public'::regnamespace) FROM pg_database WHERE datname=current_database()").fetch_one(&mut *c).await?;
    if !clean {
        return Err(sqlx::Error::Protocol("unexpected research objects".into()));
    }
    migrations().run(&mut *c).await?;
    let mut tx = c.begin().await?;
    sqlx::query("INSERT INTO openmis_research.identity(binding) VALUES ($1)")
        .bind(binding)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT set_config('openmis.reader',$1,true)")
        .bind(reader)
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('GRANT USAGE ON SCHEMA openmis_research TO %I',current_setting('openmis.reader')); EXECUTE format('GRANT SELECT ON ALL TABLES IN SCHEMA openmis_research TO %I',current_setting('openmis.reader')); END $$;").execute(&mut *tx).await?;
    tx.commit().await
}

pub async fn verify(c: &mut PgConnection) -> Result<(), sqlx::Error> {
    // A successful ledger alone cannot prove that the live relations and
    // grant guard still exist, or that a public role cannot read the data.
    let safe: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS(
             SELECT FROM pg_roles WHERE pg_has_role(oid,'MEMBER')
               AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls
                    OR (rolcanlogin AND rolname!=current_user)))
         AND NOT has_schema_privilege('openmis_research','CREATE')
         AND (SELECT array_agg(relname::text ORDER BY relname::text COLLATE \"C\")
              FROM pg_class WHERE relnamespace='openmis_research'::regnamespace AND relkind='r')
             = ARRAY['_sqlx_migrations','administrator','enrollment','identity','space']
         AND NOT EXISTS (
             SELECT FROM pg_class t JOIN pg_namespace n ON n.oid=t.relnamespace
             WHERE n.nspname='openmis_research' AND t.relkind='r'
             AND (t.relowner<>n.nspowner OR t.relrowsecurity OR t.relhasrules
                  OR NOT has_table_privilege(t.oid,'SELECT')
                  OR has_table_privilege(t.oid,'INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER')
                  OR EXISTS(SELECT FROM aclexplode(t.relacl) WHERE grantee=0)))
         AND EXISTS (
             SELECT FROM pg_trigger t JOIN pg_proc f ON f.oid=t.tgfoid
             JOIN pg_class s ON s.oid=t.tgrelid
             WHERE s.oid='openmis_research.space'::regclass
             AND t.tgname='authorize_space' AND t.tgenabled='O'
             AND f.oid='openmis_research.authorize_space()'::regprocedure
             AND f.prosecdef AND f.proowner=s.relowner)",
    )
    .fetch_one(&mut *c)
    .await?;
    if !safe {
        return Err(sqlx::Error::Protocol("unsafe reader".into()));
    }
    let rows = sqlx::query(
        "SELECT version,checksum,success FROM openmis_research._sqlx_migrations ORDER BY version",
    )
    .fetch_all(c)
    .await?;
    let expected = migrations();
    if rows.len() != expected.iter().count()
        || rows.iter().zip(expected.iter()).any(|(r, m)| {
            r.try_get::<i64, _>("version").ok() != Some(m.version)
                || r.try_get::<bool, _>("success").ok() != Some(true)
                || r.try_get::<Vec<u8>, _>("checksum").ok().as_deref() != Some(m.checksum.as_ref())
        })
    {
        return Err(sqlx::Error::Protocol("invalid migration history".into()));
    }
    Ok(())
}
