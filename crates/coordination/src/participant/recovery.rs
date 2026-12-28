//! Restricted decision executor. It has no business-SQL or prepare interface and
//! can assume only original owners named in the current verified fencing record.
use super::{
    postgres::{self, Identity, NativeState},
    *,
};
use crate::fencing::{DatabaseTarget, FenceError};
use sqlx::{
    ConnectOptions, Connection, PgPool, Postgres,
    pool::PoolConnection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, time::Duration};

pub struct PgRecoverySettings {
    pub resource: String,
    pub database_url: String,
    pub database: String,
    pub role: String,
    pub system_identifier: String,
    pub max_connections: u32,
    pub statement_timeout_seconds: u32,
}
impl fmt::Debug for PgRecoverySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgRecoverySettings")
            .field("resource", &self.resource)
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryState {
    NeverStarted,
    Prepared,
    Committed,
    Aborted,
    Unknown,
}
#[derive(Clone)]
pub struct PgRecoveryParticipant {
    store: ControlStore,
    epoch: i64,
    target: DatabaseTarget,
    pool: PgPool,
}

async fn target(
    store: &ControlStore,
    epoch: i64,
    resource: &str,
) -> Result<DatabaseTarget, ParticipantError> {
    let ownership = store.recovery_ownership(epoch).await.map_err(|e| {
        if e == FenceError::Unavailable {
            ParticipantError::Unavailable
        } else {
            ParticipantError::StaleOwner
        }
    })?;
    ownership
        .inventory()
        .databases
        .iter()
        .find(|d| d.resource == resource)
        .cloned()
        .ok_or(ParticipantError::WrongIdentity)
}
async fn verify_login(
    connection: &mut PgConnection,
    target: &DatabaseTarget,
) -> Result<(), ParticipantError> {
    let row=sqlx::query("SELECT current_database() AS database,current_user AS role,session_user AS session_role,r.rolcanlogin,r.rolinherit,r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls AS powerful FROM pg_roles r WHERE r.rolname=current_user").fetch_one(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if row.get::<String, _>("database") != target.database
        || row.get::<String, _>("role") != target.recovery_role
        || row.get::<String, _>("session_role") != target.recovery_role
    {
        return Err(ParticipantError::WrongIdentity);
    }
    if !row.get::<bool, _>("rolcanlogin")
        || row.get::<bool, _>("rolinherit")
        || row.get::<bool, _>("powerful")
    {
        return Err(ParticipantError::UnsafePrincipal);
    }
    let powerful:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles r WHERE pg_has_role(r.oid,'MEMBER') AND ((r.rolname<>current_user AND NOT r.rolname=ANY($1)) OR r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls OR r.oid IN (SELECT datdba FROM pg_database WHERE datname=current_database()) OR r.oid IN (SELECT nspowner FROM pg_namespace WHERE left(nspname,3)<>'pg_' AND nspname<>'information_schema'))) OR EXISTS(SELECT 1 FROM pg_auth_members m JOIN pg_roles r ON r.oid=m.member WHERE r.rolname=current_user AND m.admin_option) OR to_regclass('openmis_control.identity') IS NOT NULL").bind(&target.retired_roles).fetch_one(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if powerful {
        return Err(ParticipantError::UnsafePrincipal);
    }
    let owners=sqlx::query("SELECT rolname,rolcanlogin,pg_has_role(oid,'SET') AS assumable FROM pg_roles WHERE rolname=ANY($1)").bind(&target.retired_roles).fetch_all(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if owners.len() != target.retired_roles.len()
        || owners
            .iter()
            .any(|r| r.get::<bool, _>("rolcanlogin") || !r.get::<bool, _>("assumable"))
    {
        return Err(ParticipantError::UnsafePrincipal);
    }
    let active: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE usename=ANY($1))")
            .bind(&target.retired_roles)
            .fetch_one(connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
    if active {
        return Err(ParticipantError::StaleOwner);
    }
    Ok(())
}
impl PgRecoveryParticipant {
    pub async fn connect(
        store: ControlStore,
        epoch: i64,
        settings: PgRecoverySettings,
    ) -> Result<Self, ParticipantError> {
        if !(1..=1024).contains(&settings.max_connections)
            || !(1..=3600).contains(&settings.statement_timeout_seconds)
        {
            return Err(ParticipantError::Invalid);
        }
        let expected = target(&store, epoch, &settings.resource).await?;
        if expected.database != settings.database
            || expected.system_identifier != settings.system_identifier
            || expected.recovery_role != settings.role
        {
            return Err(ParticipantError::WrongIdentity);
        }
        let url = url::Url::parse(&settings.database_url).map_err(|_| ParticipantError::Invalid)?;
        if !matches!(url.scheme(), "postgres" | "postgresql")
            || url.username().is_empty()
            || (url.host().is_none()
                && !url.query_pairs().any(|(k, v)| k == "host" && !v.is_empty()))
        {
            return Err(ParticipantError::Invalid);
        }
        let options = PgConnectOptions::from_str(&settings.database_url)
            .map_err(|_| ParticipantError::Invalid)?
            .disable_statement_logging()
            .application_name("openmis-recovery")
            .options([(
                "statement_timeout",
                (settings.statement_timeout_seconds * 1000).to_string(),
            )]);
        if options.get_database() != Some(settings.database.as_str())
            || options.get_username() != settings.role
        {
            return Err(ParticipantError::WrongIdentity);
        }
        let mut probe = tokio::time::timeout(
            Duration::from_secs(15),
            PgConnection::connect_with(&options),
        )
        .await
        .map_err(|_| ParticipantError::Unavailable)?
        .map_err(|_| ParticipantError::Unavailable)?;
        verify_login(&mut probe, &expected).await?;
        probe
            .close()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        let pool = PgPoolOptions::new()
            .max_connections(settings.max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .connect_lazy_with(options);
        let driver = Self {
            store,
            epoch,
            target: expected,
            pool,
        };
        driver.verify_prepared_inventory().await?;
        Ok(driver)
    }
    /// An old owner may have prepared work outside the durable inventory. Never
    /// infer its disposition or silently clear the generation in that situation.
    pub(crate) async fn verify_prepared_inventory(&self) -> Result<(), ParticipantError> {
        self.guard().await?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        connection.close_on_drop();
        verify_login(&mut connection, &self.target).await?;
        let owner = self
            .target
            .retired_roles
            .first()
            .ok_or(ParticipantError::WrongIdentity)?;
        self.assume_owner(&mut connection, owner).await?;
        let native = sqlx::query("SELECT gid,owner::text,transaction::text AS xid FROM pg_prepared_xacts WHERE database=current_database() AND owner=ANY($1) ORDER BY gid LIMIT 1025")
            .bind(&self.target.retired_roles).fetch_all(&mut *connection).await.map_err(|_| ParticipantError::Unavailable)?;
        if native.len() > 1024 {
            return Err(ParticipantError::Capacity);
        }
        let gids: Vec<String> = native.iter().map(|r| r.get("gid")).collect();
        let declared = sqlx::query("SELECT transaction_id,owner_role,full_xid FROM openmis_control.participant WHERE kind='postgresql' AND resource=$1 AND system_identifier=$2 AND database_name=$3 AND generation_epoch<$4 AND transaction_id=ANY($5)")
            .bind(&self.target.resource).bind(&self.target.system_identifier).bind(&self.target.database).bind(self.epoch).bind(&gids)
            .fetch_all(&self.store.pool).await.map_err(|_|ParticipantError::Unavailable)?;
        if declared.len() != native.len() {
            return Err(ParticipantError::IntegrityIncident);
        }
        for row in native {
            let gid: String = row.get("gid");
            let expected = declared
                .iter()
                .find(|r| r.get::<String, _>("transaction_id") == gid)
                .ok_or(ParticipantError::IntegrityIncident)?;
            let xid = expected
                .get::<Option<String>, _>("full_xid")
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or(ParticipantError::IntegrityIncident)?;
            if expected.get::<Option<String>, _>("owner_role").as_deref()
                != Some(row.get::<&str, _>("owner"))
                || (xid & u64::from(u32::MAX)).to_string() != row.get::<String, _>("xid")
            {
                return Err(ParticipantError::IntegrityIncident);
            }
        }
        self.guard().await
    }
    async fn guard(&self) -> Result<(), ParticipantError> {
        if target(&self.store, self.epoch, &self.target.resource).await? != self.target {
            return Err(ParticipantError::WrongIdentity);
        }
        Ok(())
    }
    fn matches(&self, ticket: &ParticipantRecord) -> Result<(), ParticipantError> {
        if ticket.kind != "postgresql"
            || ticket.resource != self.target.resource
            || ticket.database.as_deref() != Some(&self.target.database)
            || ticket.system_identifier.as_deref() != Some(&self.target.system_identifier)
            || ticket.generation_epoch >= self.epoch
            || ticket
                .owner_role
                .as_ref()
                .is_none_or(|r| !self.target.retired_roles.contains(r))
            || !valid_gid(&ticket.transaction_id)
        {
            return Err(ParticipantError::WrongIdentity);
        }
        Ok(())
    }
    async fn assume(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<PoolConnection<Postgres>, ParticipantError> {
        self.matches(ticket)?;
        self.guard().await?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        connection.close_on_drop();
        verify_login(&mut connection, &self.target).await?;
        let owner = ticket
            .owner_role
            .as_ref()
            .ok_or(ParticipantError::WrongIdentity)?;
        self.assume_owner(&mut connection, owner).await?;
        Ok(connection)
    }
    async fn assume_owner(
        &self,
        connection: &mut PgConnection,
        owner: &str,
    ) -> Result<(), ParticipantError> {
        if owner.is_empty()
            || owner.len() > 63
            || !owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ParticipantError::Invalid);
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("SET ROLE \"{owner}\"")))
            .execute(&mut *connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        postgres::verify_identity(
            connection,
            &Identity {
                resource: self.target.resource.clone(),
                database: self.target.database.clone(),
                role: owner.to_owned(),
                system_identifier: self.target.system_identifier.clone(),
                budget: 1,
            },
            &self.target.recovery_role,
            false,
        )
        .await?;
        Ok(())
    }
    async fn native_state(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<NativeState, ParticipantError> {
        let mut connection = self.assume(ticket).await?;
        let state = postgres::observe_native(&mut connection, ticket).await?;
        // Starting is durable before allocating/persisting the XID. No business
        // connection is returned before XID persistence; a verified fence closes
        // that crash window without inferring an outcome from an absent GID alone.
        Ok(
            if state == NativeState::Unknown
                && ticket.full_xid.is_none()
                && ticket.state == ParticipantState::Preparing
            {
                NativeState::NeverStarted
            } else {
                state
            },
        )
    }
    pub async fn observe(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<RecoveryState, ParticipantError> {
        self.guard().await?;
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(&mut tx, &ticket.operation_id, self.epoch, true).await?;
        let actual = record(&mut tx, &ticket.operation_id, &ticket.resource).await?;
        self.matches(&actual)?;
        if actual.transaction_id != ticket.transaction_id {
            return Err(ParticipantError::WrongIdentity);
        }
        tx.commit()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        Ok(match self.native_state(&actual).await? {
            NativeState::NeverStarted => RecoveryState::NeverStarted,
            NativeState::Prepared => RecoveryState::Prepared,
            NativeState::Committed => RecoveryState::Committed,
            NativeState::Aborted => RecoveryState::Aborted,
            NativeState::Unknown => RecoveryState::Unknown,
        })
    }
    pub async fn resolve(
        &self,
        permit: &DecisionPermit,
        ticket: &ParticipantRecord,
    ) -> Result<(), ParticipantError> {
        if permit.epoch != self.epoch {
            return Err(ParticipantError::StaleOwner);
        }
        self.guard().await?;
        let actual = self.store.resolution_record(permit, ticket).await?;
        self.matches(&actual)?;
        match (actual.state, permit.outcome) {
            (ParticipantState::Committed, Outcome::Commit)
            | (ParticipantState::Aborted, Outcome::Abort) => return Ok(()),
            (ParticipantState::Committed, Outcome::Abort)
            | (ParticipantState::Aborted, Outcome::Commit) => {
                return Err(ParticipantError::IntegrityIncident);
            }
            _ => {}
        }
        let mut state = self.native_state(&actual).await?;
        if state == NativeState::Prepared {
            let mut connection = self.assume(&actual).await?;
            let verb = match permit.outcome {
                Outcome::Commit => "COMMIT PREPARED",
                Outcome::Abort => "ROLLBACK PREPARED",
            };
            let _transport = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "{verb} '{}'",
                actual.transaction_id
            )))
            .execute(&mut *connection)
            .await;
            let _closed = connection.close().await;
            state = self.native_state(&actual).await?;
        }
        match (state, permit.outcome) {
            (NativeState::Committed, Outcome::Commit) => {
                self.store
                    .note_resolved(permit, &actual, "fenced-native-xid-committed")
                    .await
            }
            (NativeState::Aborted | NativeState::NeverStarted, Outcome::Abort) => {
                self.store
                    .note_resolved(permit, &actual, "fenced-native-abort-verified")
                    .await
            }
            (NativeState::Committed, Outcome::Abort)
            | (NativeState::Aborted | NativeState::NeverStarted, Outcome::Commit) => {
                Err(ParticipantError::IntegrityIncident)
            }
            _ => Err(ParticipantError::UnknownOutcome),
        }
    }
}
