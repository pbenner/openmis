//! Privileged setup owns a single, bounded PostgreSQL maintenance session.
use super::{
    Binding, Failure, Result, connect, identity, inspect,
    recovery::{self, Resume},
    reservation,
};
use crate::control::DatabaseConfig;
use sqlx::{PgConnection, postgres::PgConnectOptions};
use std::collections::BTreeSet;

pub struct Setup {
    pub enrollment: Option<openmis_compatibility::standalone::access::Enrollment>,
    pub maintenance: PgConnectOptions,
    pub control_owner: Option<DatabaseConfig>,
    pub research_owner: Option<PgConnectOptions>,
}
pub struct Targets {
    pub control: DatabaseConfig,
    pub reader: PgConnectOptions,
}

pub(super) fn database(o: &PgConnectOptions) -> Result<&str> {
    o.get_database().ok_or(Failure("database_name_required"))
}
fn identifier(s: &str) -> Result<&str> {
    if s.len() > 63
        || s.is_empty()
        || !s
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
    {
        return Err(Failure("invalid_identifier"));
    }
    Ok(s)
}
pub(super) async fn create(c: &mut PgConnection, db: &str, owner: &str) -> Result<()> {
    let (db, owner) = (identifier(db)?, identifier(owner)?);
    // Identifiers cannot be parameters. Both are ASCII allowlisted and quoted.
    let stmt = format!(r#"CREATE DATABASE "{db}" WITH OWNER "{owner}" TEMPLATE template0"#);
    if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(stmt))
        .execute(&mut *c)
        .await
    {
        if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("42P04") {
            // A competing creator outside our locks cannot prove a matching marker.
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_database WHERE datname=$1)")
                    .bind(db)
                    .fetch_one(c)
                    .await?;
            return Err(Failure(if exists {
                "inspection_required"
            } else {
                "initialization_busy"
            }));
        }
        return Err(e.into());
    }
    Ok(())
}
pub(super) async fn check_owner(opts: &PgConnectOptions, cluster: &str) -> Result<()> {
    let mut c = connect(opts).await?;
    let valid:bool=sqlx::query_scalar("SELECT datname=$1 AND pg_get_userbyid(datdba)=current_user AND current_user=$2 AND session_user=current_user FROM pg_database WHERE datname=current_database()").bind(database(opts)?).bind(opts.get_username()).fetch_one(&mut c).await?;
    if !valid || identity::cluster(&mut c).await? != cluster {
        return Err(Failure("owner_target_mismatch"));
    }
    Ok(())
}
impl Targets {
    pub(super) async fn preflight(&self, s: &Setup) -> Result<(PgConnection, Binding, Resume)> {
        let control = database(&self.control.options)?;
        let research = database(&self.reader)?;
        let maint = database(&s.maintenance)?;
        let mut c = connect(&s.maintenance).await?;
        let cluster = identity::cluster(&mut c).await?;
        let valid:bool=sqlx::query_scalar("SELECT current_database()=$1 AND current_user=$2 AND session_user=current_user AND NOT (rolsuper OR rolcreaterole OR rolreplication OR rolbypassrls) FROM pg_roles WHERE rolname=current_user").bind(maint).bind(s.maintenance.get_username()).fetch_one(&mut c).await?;
        if !valid
            || [maint, control, research]
                .into_iter()
                .collect::<BTreeSet<_>>()
                .len()
                != 3
        {
            return Err(Failure("unsafe_maintenance_role_or_target"));
        }
        reservation::lock(&mut c, control, research).await?;
        let existing = reservation::lookup(&mut c, control, research).await?;
        let names: Vec<String> =
            sqlx::query_scalar("SELECT datname::text FROM pg_database WHERE datname IN ($1,$2)")
                .bind(control)
                .bind(research)
                .fetch_all(&mut c)
                .await?;
        let phase = if let Some((b, phase)) = &existing {
            if b.cluster != cluster
                || b.maintenance != maint
                || b.reader != self.reader.get_username()
                || b.runtime != self.control.options.get_username()
            {
                return Err(Failure("reservation_conflict"));
            }
            let resume = recovery::classify(
                b,
                phase,
                inspect(&self.control.options, true).await?,
                inspect(&self.reader, false).await?,
            )?;
            if resume == Resume::Ready {
                return Ok((c, b.clone(), resume));
            }
            resume
        } else {
            if !names.is_empty() {
                return Err(Failure("unexpected_store"));
            }
            Resume::Reserved
        };
        let co = &s
            .control_owner
            .as_ref()
            .ok_or(Failure("control_owner_required"))?
            .options;
        let ro = s
            .research_owner
            .as_ref()
            .ok_or(Failure("research_owner_required"))?;
        if database(co)? != control || database(ro)? != research {
            return Err(Failure("owner_target_mismatch"));
        }
        if phase.needs_creation() {
            let allowed:bool=sqlx::query_scalar("SELECT rolcreatedb AND pg_has_role(current_user,$1,'SET') AND pg_has_role(current_user,$2,'SET') FROM pg_roles WHERE rolname=current_user").bind(co.get_username()).bind(ro.get_username()).fetch_one(&mut c).await?;
            if !allowed {
                return Err(Failure("permission_denied"));
            }
        }
        if let Some(writer) = s.enrollment.as_ref().and_then(|e| e.writer.as_ref())
            && (!openmis_compatibility::standalone::access::restricted(&mut c, writer).await?
                || [co, ro, &self.control.options, &self.reader, &s.maintenance]
                    .iter()
                    .any(|o| o.get_username() == writer))
        {
            return Err(Failure("unsafe_writer_role"));
        }
        let mut roles = BTreeSet::from([s.maintenance.get_username()]);
        for opt in [co, ro, &self.control.options, &self.reader] {
            if !roles.insert(identifier(opt.get_username())?) {
                return Err(Failure("role_conflict"));
            }
            let mut probe = connect(&opt.clone().database(maint)).await?;
            let restricted:bool=sqlx::query_scalar("SELECT current_user=$1 AND session_user=current_user AND NOT EXISTS(SELECT FROM pg_roles WHERE pg_has_role(oid,'MEMBER') AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls OR (rolcanlogin AND rolname!=current_user)))").bind(opt.get_username()).fetch_one(&mut probe).await?;
            if !restricted || identity::cluster(&mut probe).await? != cluster {
                return Err(Failure("role_or_cluster_mismatch"));
            }
        }
        if let Some((b, _)) = existing {
            if b.research_owner != ro.get_username() || b.control_owner != co.get_username() {
                return Err(Failure("owner_target_mismatch"));
            }
            return Ok((c, b, phase));
        }
        let b = Binding {
            installation_id: sqlx::query_scalar("SELECT gen_random_uuid()::text")
                .fetch_one(&mut c)
                .await?,
            cluster,
            maintenance: maint.to_owned(),
            control: control.to_owned(),
            research: research.to_owned(),
            control_owner: co.get_username().to_owned(),
            research_owner: ro.get_username().to_owned(),
            runtime: self.control.options.get_username().to_owned(),
            reader: self.reader.get_username().to_owned(),
        };
        reservation::reserve(&mut c, &b).await?;
        Ok((c, b, phase))
    }
}
