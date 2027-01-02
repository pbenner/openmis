//! Standalone-only installation protocol. Never reached from native startup.
mod provision;
mod recovery;
mod reservation;
pub use provision::{Setup, Targets};
mod identity;
pub use identity::{Binding, Store, inspect};
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub struct Failure(pub &'static str);
pub type Result<T> = std::result::Result<T, Failure>;
impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        let code = error.as_database_error().and_then(|e| e.code());
        Self(match code.as_deref() {
            Some("3D000") => "database_missing",
            Some("28P01" | "28000") => "authentication_failed",
            Some("42501") => "permission_denied",
            Some("42P04" | "23505" | "55P03") => "initialization_busy",
            _ if matches!(
                error,
                sqlx::Error::Io(_) | sqlx::Error::Tls(_) | sqlx::Error::PoolTimedOut
            ) =>
            {
                "database_unreachable"
            }
            _ => "database_verification_failed",
        })
    }
}
async fn connect(opts: &PgConnectOptions) -> Result<PgConnection> {
    tokio::time::timeout(
        Duration::from_secs(8),
        PgConnection::connect_with(&opts.clone().disable_statement_logging()),
    )
    .await
    .map_err(|_| Failure("database_timeout"))?
    .map_err(Into::into)
}

use crate::{
    control::{self, ControlStore},
    installation::{self, ActiveFamily, Installation},
};
use openmis_compatibility::standalone as research;

pub struct Ready {
    pub binding: Binding,
    pub control: ControlStore,
    pub installation: Installation,
}

impl Targets {
    async fn verify(&self, b: &Binding) -> Result<Ready> {
        if b.reader != self.reader.get_username()
            || b.runtime != self.control.options.get_username()
        {
            return Err(Failure("runtime_role_mismatch"));
        }
        let mut reader = connect(&self.reader).await?;
        research::verify(&mut reader)
            .await
            .map_err(|_| Failure("unsupported_research_schema_or_grants"))?;
        let control = ControlStore::connect(self.control.clone())
            .await
            .map_err(|_| Failure("unsupported_control_schema_or_grants"))?;
        let installation = control
            .installation()
            .await
            .map_err(|_| Failure("installation_unavailable"))?
            .ok_or(Failure("missing_registration"))?;
        if installation.id != b.installation_id
            || installation.active_family != ActiveFamily::Openmis
            || installation.epoch < 1
            || installation.release_manifest != installation::standalone_descriptor(b)
        {
            return Err(Failure("unexpected_installation"));
        }
        Ok(Ready {
            binding: b.clone(),
            control,
            installation,
        })
    }
    pub async fn attach(&self, b: &Binding) -> Result<Ready> {
        let a = inspect(&self.control.options, true).await?;
        let d = inspect(&self.reader, false).await?;
        if a != Store::Ready(b.clone()) || d != a {
            return Err(Failure("unexpected_store"));
        }
        self.verify(b).await
    }
    pub async fn create(&self, s: Setup) -> Result<Ready> {
        self.create_observed(s, |_| {}).await
    }
    /// Progress events contain phase names only, after the corresponding commit.
    pub async fn create_observed(&self, s: Setup, notify: impl Fn(&'static str)) -> Result<Ready> {
        use recovery::Resume;
        let (mut lock, b, mut phase) = self.preflight(&s).await?;
        if phase == Resume::Ready {
            return self.attach(&b).await;
        }
        let co = s.control_owner.ok_or(Failure("control_owner_required"))?;
        let ro = s.research_owner.ok_or(Failure("research_owner_required"))?;
        if phase == Resume::Reserved {
            notify("reserved");
            reservation::advance(&mut lock, &b, "reserved", "creating_control").await?;
            notify("creating_control");
            provision::create(&mut lock, &b.control, &b.control_owner).await?;
            notify("control_created");
            lock.ping().await?;
            provision::check_owner(&co.options, &b.cluster).await?;
            control::initialize(&co, &b.runtime)
                .await
                .map_err(|_| Failure("control_initialization_failed"))?;
            notify("control_migrated");
            let mut owner = connect(&co.options).await?;
            lock.ping().await?;
            installation::register_standalone(&mut owner, &b).await?;
            owner.close().await?;
            notify("control_marked");
            phase = Resume::ControlMarked;
        }

        if matches!(phase, Resume::ControlBound | Resume::ControlMarked) {
            // Revalidate the migrated control store before authorizing a second CREATE.
            let verified = ControlStore::connect(self.control.clone())
                .await
                .map_err(|_| Failure("unsupported_control_schema_or_grants"))?;
            let installed = verified
                .installation()
                .await
                .map_err(|_| Failure("installation_unavailable"))?
                .ok_or(Failure("missing_registration"))?;
            if installed.id != b.installation_id
                || installed.release_manifest != installation::standalone_descriptor(&b)
                || installed.admission_open
            {
                return Err(Failure("unexpected_installation"));
            }
            verified.close().await;
            if phase == Resume::ControlMarked {
                reservation::advance(&mut lock, &b, "creating_control", "control_bound").await?;
            }
            notify("control_bound");
            reservation::advance(&mut lock, &b, "control_bound", "creating_research").await?;
            notify("creating_research");
            provision::create(&mut lock, &b.research, &b.research_owner).await?;
            notify("research_created");
            provision::check_owner(&ro, &b.cluster).await?;
            let mut owner = connect(&ro).await?;
            lock.ping().await?;
            research::initialize(&mut owner, &serde_json::json!(b), &b.reader)
                .await
                .map_err(|_| Failure("research_initialization_failed"))?;
            owner.close().await?;
            notify("research_marked");
            phase = Resume::ResearchMarked;
        }
        let pre = self.verify(&b).await?;
        if pre.installation.admission_open
            || pre.installation.epoch != 1
            || pre.installation.mode != installation::WriteMode::ReadOnly
        {
            return Err(Failure("unexpected_installation"));
        }
        pre.control.close().await;
        if phase == Resume::ResearchMarked {
            reservation::advance(&mut lock, &b, "creating_research", "pair_bound").await?;
            phase = Resume::PairBound;
        }
        if phase == Resume::PairBound {
            notify("pair_bound");
            if let Some(mapping) = s.enrollment.as_ref() {
                let mut owner = connect(&ro).await?;
                lock.ping().await?;
                research::access::enroll(&mut owner, &serde_json::json!(b), mapping, true)
                    .await
                    .map_err(|_| Failure("initial_enrollment_failed"))?;
                owner.close().await?;
            }
            reservation::advance(&mut lock, &b, "pair_bound", "sealed").await?;
            phase = Resume::Sealed;
        }
        if phase == Resume::Sealed {
            notify("sealed");
            let mut owner = connect(&ro).await?;
            lock.ping().await?;
            if sqlx::query("UPDATE openmis_research.identity SET state='ready' WHERE binding=$1 AND state='initializing'").bind(serde_json::json!(b)).execute(&mut owner).await?.rows_affected()!=1{return Err(Failure("unexpected_store"))}
            owner.close().await?;
            phase = Resume::ResearchReady;
        }
        if phase == Resume::ResearchReady {
            notify("research_ready");
            let mut owner = connect(&co.options).await?;
            lock.ping().await?;
            if sqlx::query("UPDATE openmis_control.standalone SET state='ready' WHERE binding=$1 AND state='initializing'").bind(serde_json::json!(b)).execute(&mut owner).await?.rows_affected()!=1{return Err(Failure("unexpected_store"))}
            owner.close().await?;
            notify("control_ready");
        }
        let ready = self.attach(&b).await?;
        lock.close().await?;
        Ok(ready)
    }
}
