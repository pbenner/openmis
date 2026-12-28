//! PostgreSQL driver. Manual BEGIN uses a pool lease that is always closed on drop,
//! so an interrupted unprepared transaction can never leak back into the pool.
use super::*;
use sqlx::{
    ConnectOptions, Connection, PgPool, Postgres,
    pool::PoolConnection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, time::Duration};

pub struct PgParticipantSettings {
    pub resource: String,
    pub database_url: String,
    pub database: String,
    pub role: String,
    pub system_identifier: String,
    pub prepare_budget: u32,
    pub max_connections: u32,
    pub statement_timeout_seconds: u32,
}
impl fmt::Debug for PgParticipantSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgParticipantSettings")
            .field("resource", &self.resource)
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}
#[derive(Clone)]
pub(super) struct Identity {
    pub resource: String,
    pub database: String,
    pub role: String,
    pub system_identifier: String,
    pub budget: u32,
}
#[derive(Clone)]
pub struct PgParticipant {
    pool: PgPool,
    identity: Identity,
}
pub struct PgWriteTransaction {
    connection: PoolConnection<Postgres>,
    driver: PgParticipant,
    store: ControlStore,
    ticket: ParticipantRecord,
}
/// A pre-admission transaction is restricted by the trusted adapter contract to
/// authorization/precondition reads and canonical locks. No business mutations.
pub struct PgValidationTransaction {
    connection: PoolConnection<Postgres>,
    driver: PgParticipant,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NativeState {
    Prepared,
    Committed,
    Aborted,
    Unknown,
    NeverStarted,
}

async fn verify(
    connection: &mut PgConnection,
    expected: &Identity,
) -> Result<(), ParticipantError> {
    verify_identity(connection, expected, &expected.role, true).await
}
pub(super) async fn verify_identity(
    connection: &mut PgConnection,
    expected: &Identity,
    session: &str,
    login: bool,
) -> Result<(), ParticipantError> {
    let row=sqlx::query("SELECT current_database() AS database,current_user AS role,session_user AS session_role,r.rolcanlogin,r.rolsuper,r.rolcreatedb,r.rolcreaterole,r.rolreplication,r.rolbypassrls,current_setting('max_prepared_transactions')::int AS capacity,pg_get_userbyid(d.datdba) AS database_owner FROM pg_roles r JOIN pg_database d ON d.datname=current_database() WHERE r.rolname=current_user").fetch_one(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if row.get::<String, _>("database") != expected.database
        || row.get::<String, _>("role") != expected.role
        || row.get::<String, _>("session_role") != session
    {
        return Err(ParticipantError::WrongIdentity);
    }
    if row.get::<bool, _>("rolcanlogin") != login
        || row.get::<String, _>("database_owner") == expected.role
        || [
            "rolsuper",
            "rolcreatedb",
            "rolcreaterole",
            "rolreplication",
            "rolbypassrls",
        ]
        .iter()
        .any(|key| row.get::<bool, _>(*key))
    {
        return Err(ParticipantError::UnsafePrincipal);
    }
    let powerful:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles r WHERE pg_has_role(r.oid,'MEMBER') AND ((r.rolcanlogin AND r.rolname<>current_user) OR r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls OR r.oid IN (SELECT datdba FROM pg_database WHERE datname=current_database()) OR r.oid IN (SELECT nspowner FROM pg_namespace WHERE left(nspname,3)<>'pg_' AND nspname<>'information_schema'))) OR to_regclass('openmis_control.identity') IS NOT NULL").fetch_one(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if powerful {
        return Err(ParticipantError::UnsafePrincipal);
    }
    let actual: String =
        sqlx::query_scalar("SELECT system_identifier::text FROM pg_control_system()")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
    if actual != expected.system_identifier {
        return Err(ParticipantError::WrongIdentity);
    }
    if row.get::<i32, _>("capacity")
        < i32::try_from(expected.budget).map_err(|_| ParticipantError::Invalid)?
    {
        return Err(ParticipantError::Capacity);
    }
    Ok(())
}
pub(super) async fn observe_native(
    connection: &mut PgConnection,
    ticket: &ParticipantRecord,
) -> Result<NativeState, ParticipantError> {
    let row=sqlx::query("SELECT transaction::text AS xid,owner::text,database::text FROM pg_prepared_xacts WHERE gid=$1").bind(&ticket.transaction_id).fetch_optional(&mut *connection).await.map_err(|_|ParticipantError::Unavailable)?;
    if let Some(row) = row {
        let xid = ticket
            .full_xid
            .as_deref()
            .ok_or(ParticipantError::IntegrityIncident)?
            .parse::<u64>()
            .map_err(|_| ParticipantError::IntegrityIncident)?;
        if row.get::<String, _>("database")
            != ticket
                .database
                .as_deref()
                .ok_or(ParticipantError::WrongIdentity)?
            || row.get::<String, _>("owner")
                != ticket
                    .owner_role
                    .as_deref()
                    .ok_or(ParticipantError::WrongIdentity)?
            || row.get::<String, _>("xid") != (xid & u64::from(u32::MAX)).to_string()
        {
            return Err(ParticipantError::IntegrityIncident);
        }
        return Ok(NativeState::Prepared);
    }
    let Some(xid) = &ticket.full_xid else {
        return Ok(if ticket.state == ParticipantState::Declared {
            NativeState::NeverStarted
        } else {
            NativeState::Unknown
        });
    };
    let status: Option<String> = sqlx::query_scalar("SELECT pg_xact_status($1::text::xid8)")
        .bind(xid)
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| ParticipantError::Unavailable)?;
    Ok(match status.as_deref() {
        Some("committed") => NativeState::Committed,
        Some("aborted") => NativeState::Aborted,
        _ => NativeState::Unknown,
    })
}
impl PgParticipant {
    pub(crate) fn database_name(&self) -> &str {
        &self.identity.database
    }
    pub async fn validation(&self) -> Result<PgValidationTransaction, ParticipantError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        connection.close_on_drop();
        verify(&mut connection, &self.identity).await?;
        sqlx::raw_sql("BEGIN")
            .execute(&mut *connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        Ok(PgValidationTransaction {
            connection,
            driver: self.clone(),
        })
    }
    pub async fn connect(settings: PgParticipantSettings) -> Result<Self, ParticipantError> {
        let url = url::Url::parse(&settings.database_url).map_err(|_| ParticipantError::Invalid)?;
        if !matches!(url.scheme(), "postgres" | "postgresql")
            || url.username().is_empty()
            || (url.host().is_none()
                && !url
                    .query_pairs()
                    .any(|(key, value)| key == "host" && !value.is_empty()))
            || settings.resource.is_empty()
            || settings.resource.len() > 128
            || !settings
                .resource
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || settings.system_identifier.is_empty()
            || !(1..=1024).contains(&settings.prepare_budget)
            || !(1..=1024).contains(&settings.max_connections)
            || !(1..=3600).contains(&settings.statement_timeout_seconds)
        {
            return Err(ParticipantError::Invalid);
        }
        let options = PgConnectOptions::from_str(&settings.database_url)
            .map_err(|_| ParticipantError::Invalid)?
            .disable_statement_logging()
            .application_name("openmis-participant")
            .options([(
                "statement_timeout",
                (settings.statement_timeout_seconds * 1000).to_string(),
            )]);
        if options.get_database() != Some(settings.database.as_str())
            || options.get_username() != settings.role
        {
            return Err(ParticipantError::WrongIdentity);
        }
        let identity = Identity {
            resource: settings.resource,
            database: settings.database,
            role: settings.role,
            system_identifier: settings.system_identifier,
            budget: settings.prepare_budget,
        };
        let mut probe = tokio::time::timeout(
            Duration::from_secs(15),
            PgConnection::connect_with(&options),
        )
        .await
        .map_err(|_| ParticipantError::Unavailable)?
        .map_err(|_| ParticipantError::Unavailable)?;
        verify(&mut probe, &identity).await?;
        probe
            .close()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        let expected = identity.clone();
        let pool = PgPoolOptions::new()
            .max_connections(settings.max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(move |connection, _| {
                let expected = expected.clone();
                Box::pin(async move {
                    verify(connection, &expected)
                        .await
                        .map_err(|_| sqlx::Error::Protocol("participant_identity_rejected".into()))
                })
            })
            .connect_lazy_with(options);
        Ok(Self { pool, identity })
    }
    pub async fn admission(&self) -> Result<ParticipantAdmission, ParticipantError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        self.admission_on(&mut connection).await
    }
    async fn admission_on(
        &self,
        connection: &mut PgConnection,
    ) -> Result<ParticipantAdmission, ParticipantError> {
        verify(connection, &self.identity).await?;
        let prepared: Vec<String> = sqlx::query_scalar("SELECT gid FROM pg_prepared_xacts")
            .fetch_all(connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        Ok(ParticipantAdmission {
            resource: self.identity.resource.clone(),
            storage: None,
            postgres: Some(PgAdmission {
                system_identifier: self.identity.system_identifier.clone(),
                database: self.identity.database.clone(),
                role: self.identity.role.clone(),
                budget: self.identity.budget,
                prepared: prepared.into_iter().collect(),
            }),
        })
    }
    fn matches(&self, ticket: &ParticipantRecord) -> Result<(), ParticipantError> {
        if ticket.kind != "postgresql"
            || ticket.resource != self.identity.resource
            || ticket.system_identifier.as_deref() != Some(&self.identity.system_identifier)
            || ticket.database.as_deref() != Some(&self.identity.database)
            || ticket.owner_role.as_deref() != Some(&self.identity.role)
            || !valid_gid(&ticket.transaction_id)
        {
            return Err(ParticipantError::WrongIdentity);
        }
        Ok(())
    }
    pub async fn begin(
        &self,
        store: &ControlStore,
        mut ticket: ParticipantRecord,
    ) -> Result<PgWriteTransaction, ParticipantError> {
        self.matches(&ticket)?;
        store.start_participant(&ticket).await?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        connection.close_on_drop();
        sqlx::raw_sql("BEGIN")
            .execute(&mut *connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        let xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        store.attach_native_xid(&ticket, &xid).await?;
        ticket.full_xid = Some(xid);
        Ok(PgWriteTransaction {
            connection,
            driver: self.clone(),
            store: store.clone(),
            ticket,
        })
    }
    async fn native_state(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<NativeState, ParticipantError> {
        self.matches(ticket)?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        observe_native(&mut connection, ticket).await
    }
    pub async fn resolve(
        &self,
        store: &ControlStore,
        permit: &DecisionPermit,
        ticket: &ParticipantRecord,
    ) -> Result<(), ParticipantError> {
        self.matches(ticket)?;
        let actual = store.resolution_record(permit, ticket).await?;
        match (actual.state, permit.outcome) {
            (ParticipantState::Committed, Outcome::Commit)
            | (ParticipantState::Aborted, Outcome::Abort) => return Ok(()),
            (ParticipantState::Committed, Outcome::Abort)
            | (ParticipantState::Aborted, Outcome::Commit) => {
                return Err(ParticipantError::IntegrityIncident);
            }
            (ParticipantState::Declared, Outcome::Abort) => {
                return store
                    .note_resolved(permit, &actual, "never-started-before-abort")
                    .await;
            }
            _ => {}
        }
        let mut state = self.native_state(&actual).await?;
        if state == NativeState::Prepared {
            let verb = match permit.outcome {
                Outcome::Commit => "COMMIT PREPARED",
                Outcome::Abort => "ROLLBACK PREPARED",
            };
            // Utility commands do not accept bind parameters. The GID is generated
            // by the control store and checked against a quote-free ASCII alphabet.
            let statement = sqlx::AssertSqlSafe(format!("{verb} '{}'", actual.transaction_id));
            let _result = sqlx::raw_sql(statement).execute(&self.pool).await;
            // Connection errors are ambiguous. Verify the recorded native XID;
            // never infer abort or success from the transport result alone.
            state = self.native_state(&actual).await?;
        }
        match (state, permit.outcome) {
            (NativeState::Committed, Outcome::Commit) => {
                store
                    .note_resolved(permit, &actual, "native-xid-committed")
                    .await
            }
            (NativeState::Aborted, Outcome::Abort) => {
                store
                    .note_resolved(permit, &actual, "native-xid-aborted")
                    .await
            }
            (NativeState::Committed, Outcome::Abort) | (NativeState::Aborted, Outcome::Commit) => {
                Err(ParticipantError::IntegrityIncident)
            }
            _ => Err(ParticipantError::UnknownOutcome),
        }
    }
}
impl PgValidationTransaction {
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.connection
    }
    pub async fn admission(&mut self) -> Result<ParticipantAdmission, ParticipantError> {
        self.driver.admission_on(&mut self.connection).await
    }
    pub async fn attach(
        mut self,
        store: &ControlStore,
        mut ticket: ParticipantRecord,
    ) -> Result<PgWriteTransaction, ParticipantError> {
        self.driver.matches(&ticket)?;
        store.start_participant(&ticket).await?;
        let xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
            .fetch_one(&mut *self.connection)
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        store.attach_native_xid(&ticket, &xid).await?;
        ticket.full_xid = Some(xid);
        Ok(PgWriteTransaction {
            connection: self.connection,
            driver: self.driver,
            store: store.clone(),
            ticket,
        })
    }
}
impl PgWriteTransaction {
    pub async fn rollback(mut self) -> Result<(), ParticipantError> {
        let result = sqlx::raw_sql("ROLLBACK")
            .execute(&mut *self.connection)
            .await;
        let closed = self.connection.close().await;
        result
            .and(closed)
            .map(|_| ())
            .map_err(|_| ParticipantError::Unavailable)
    }
    /// Only trusted versioned adapters receive this connection. The public API
    /// never accepts SQL, role names or prepared-transaction commands.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.connection
    }
    pub async fn prepare(mut self) -> Result<(), ParticipantError> {
        self.store.before_native_prepare(&self.ticket).await?;
        let statement = sqlx::AssertSqlSafe(format!(
            "PREPARE TRANSACTION '{}'",
            self.ticket.transaction_id
        ));
        let _result = sqlx::raw_sql(statement)
            .execute(&mut *self.connection)
            .await;
        self.connection
            .close()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        if self.driver.native_state(&self.ticket).await? != NativeState::Prepared {
            return Err(ParticipantError::UnknownOutcome);
        }
        self.store
            .note_prepared(&self.ticket, "native-prepared-verified")
            .await
    }
}
