//! Explicit bindings for the isolated governance harness, never production config.
use openmis_coordination::control::{ControlStore, DatabaseConfig};
use openmis_server::review::authority::{AuthorityRegistry, ReviewAuthority, ReviewMode};
use serde::Deserialize;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connection {
    pub url_file: PathBuf,
    pub database: String,
    pub role: String,
}
impl Connection {
    pub fn endpoint(&self, base: &Path) -> Result<String, String> {
        let path = crate::fencing::path(base, &self.url_file)?;
        let text = crate::fencing::private_text(&path, 16_384)?;
        let text = text.trim().to_owned();
        self.configuration(text.clone(), 4)?;
        Ok(text)
    }
    fn configuration(&self, text: String, capacity: u32) -> Result<DatabaseConfig, String> {
        DatabaseConfig::new(text, self.database.clone(), self.role.clone(), capacity)
            .map_err(|_| "Invalid fixture database binding".into())
    }
    pub async fn pool(&self, base: &Path, read_only: bool) -> Result<PgPool, String> {
        self.sized_pool(base, read_only, 4).await
    }
    pub async fn sized_pool(
        &self,
        base: &Path,
        read_only: bool,
        capacity: u32,
    ) -> Result<PgPool, String> {
        let options: PgConnectOptions = self
            .endpoint(base)?
            .parse()
            .map_err(|_| "Invalid fixture endpoint")?;
        if read_only {
            openmis_compatibility::connection::read_pool(options, capacity, 60)
                .await
                .map_err(|_| "Native fixture reader privileges rejected".into())
        } else {
            let pool = PgPoolOptions::new()
                .max_connections(capacity)
                .connect_with(options.disable_statement_logging())
                .await
                .map_err(|_| "Fixture connection unavailable")?;
            let actual: (String, String) = sqlx::query_as("SELECT current_database(),current_user")
                .fetch_one(&pool)
                .await
                .map_err(|_| "Fixture connection identity unavailable")?;
            if actual != (self.database.clone(), self.role.clone()) {
                return Err("Fixture database identity mismatch".into());
            }
            Ok(pool)
        }
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ControlledAuthority {
    pub policy: ReviewAuthority,
    pub maintainers: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Core {
    pub installation: String,
    pub epoch: i64,
    /// Opt in only for persistent load replicas and their workers.
    #[serde(default)]
    pub load_profile: bool,
    pub control: Connection,
    pub review_database: String,
    pub native_read: Connection,
    pub project_authorization: bool,
    pub authorities: Vec<ControlledAuthority>,
    pub repositories: BTreeMap<String, String>,
    #[serde(default)]
    pub records: Option<super::records::Settings>,
    #[serde(default)]
    pub files: Option<super::files::Settings>,
    /// Optional, shared by the read-only API and fenced access worker.
    #[serde(default)]
    pub access_authentication: Option<PathBuf>,
    /// Real local protocol peer, enabled only by isolated SDK fixture settings.
    #[serde(default)]
    pub sdk_identity_provider: bool,
    #[serde(default)]
    pub sdk_assessment: Option<super::assessment::Settings>,
}
impl Core {
    pub async fn source_pool(&self, base: &Path) -> Result<PgPool, String> {
        if self.review_database == self.control.database
            || !self.review_database.starts_with("governance_reviews_")
            || self.review_database.len() > 63
            || !self
                .review_database
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err("Separate explicitly named review fixture database required".into());
        }
        let options: PgConnectOptions = self
            .control
            .endpoint(base)?
            .parse()
            .map_err(|_| "Invalid fixture endpoint")?;
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(
                options
                    .database(&self.review_database)
                    .disable_statement_logging(),
            )
            .await
            .map_err(|_| "Controlled source database unavailable")?;
        let actual: (String, String) = sqlx::query_as("SELECT current_database(),current_user")
            .fetch_one(&pool)
            .await
            .map_err(|_| "Controlled source identity unavailable")?;
        if actual != (self.review_database.clone(), self.control.role.clone()) {
            return Err("Controlled source identity mismatch".into());
        }
        Ok(pool)
    }
    pub fn registry(&self) -> Result<AuthorityRegistry, String> {
        if self.authorities.iter().any(|a| {
            !a.policy.fixture_only
                || a.maintainers.is_empty()
                || a.maintainers.len() > 32
                || a.maintainers.iter().any(|s| s.is_empty() || s.len() > 128)
        }) {
            return Err("Controlled fixture authorities and maintainers are required".into());
        }
        AuthorityRegistry::new(
            self.authorities.iter().map(|a| a.policy.clone()).collect(),
            ReviewMode::Fixture,
        )
        .map_err(|_| "Invalid controlled source policy".into())
    }
    pub async fn store(&self, base: &Path) -> Result<ControlStore, String> {
        self.registry()?;
        let store = ControlStore::connect(self.control.configuration(
            self.control.endpoint(base)?,
            if self.load_profile { 8 } else { 4 },
        )?)
        .await
        .map_err(|_| "Fixture control store unavailable")?;
        let i = store
            .installation()
            .await
            .map_err(|_| "Fixture installation unavailable")?
            .ok_or("Fixture installation missing")?;
        if self.installation.is_empty()
            || self.epoch < 1
            || i.id != self.installation
            || i.epoch != self.epoch
            || i.release_manifest["native_cycle_fixture"] != true
        {
            return Err(
                "Only an explicitly provisioned native-cycle fixture generation is allowed".into(),
            );
        }
        Ok(store)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Participant {
    pub resource: String,
    pub connection: Connection,
    pub system_identifier: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoadSessions {
    pub native_user_name: String,
    pub count: u32,
    pub output: PathBuf,
}
fn session_lifetime() -> u32 {
    1800
}
fn background_projection() -> bool {
    true
}
fn session_users() -> Vec<String> {
    vec!["fixture_admin".into(), "fixture_observer".into()]
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    CollaborationNativeFault {
        connection: Connection,
        fault: super::collaboration_faults::Fault,
    },
    CollaborationProbe {
        probe: super::collaboration_probe::Kind,
    },
    SearchProjection {
        steps: usize,
    },
    SearchForeignCursor {
        request: serde_json::Value,
        token: String,
    },
    SearchEvaluate {
        schema: super::search_probe::Definitions,
        cases: BTreeMap<String, super::search_probe::Case>,
    },
    GuidanceFault {
        connection: Connection,
        fault: super::guidance_fault::Kind,
        restore: bool,
        backup: PathBuf,
    },
    PermissionFault {
        connection: Connection,
        restore: bool,
    },
    Recover {
        participants: Vec<Participant>,
        main_resource: String,
        operation_id: String,
        #[serde(default)]
        operation_kind: Option<String>,
        #[serde(default)]
        cleanup_staging: bool,
    },
    FileMaintenance {
        now: i64,
        expire: bool,
        reclaim: bool,
    },
    Serve {
        bind: SocketAddr,
        #[serde(default = "session_lifetime")]
        session_lifetime_seconds: u32,
        #[serde(default = "session_users")]
        session_users: Vec<String>,
        #[serde(default = "background_projection")]
        background_projection: bool,
        #[serde(default)]
        socket: Option<PathBuf>,
        origin: String,
        ui: PathBuf,
        catalogs: Vec<PathBuf>,
        work_root: PathBuf,
        ready_file: PathBuf,
        #[serde(default)]
        pool_metrics_file: Option<PathBuf>,
        #[serde(default)]
        load_sessions: Option<LoadSessions>,
    },
    Dispatch {
        participants: Vec<Participant>,
        main_resource: String,
        operation_id: String,
        fault: Option<String>,
        #[serde(default)]
        crash_report: Option<PathBuf>,
        #[serde(default)]
        operation_kind: Option<String>,
        #[serde(default)]
        resume_decided: bool,
    },
    LoadDispatch {
        participants: Vec<Participant>,
        main_resource: String,
        ready_file: PathBuf,
        pool_metrics_file: PathBuf,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub format: String,
    pub fixture_only: bool,
    pub core: Core,
    pub action: Action,
}
impl Settings {
    pub fn load(path: &Path) -> Result<(Self, PathBuf), String> {
        if !path.is_absolute() {
            return Err("Absolute private governance settings required".into());
        }
        let text = crate::fencing::private_text(path, 1024 * 1024)?;
        let settings: Self =
            serde_json::from_str(&text).map_err(|_| "Invalid governance fixture configuration")?;
        if settings.format != "openmis.governance-worker/1" || !settings.fixture_only {
            return Err("Explicit governance fixture mode required".into());
        }
        Ok((
            settings,
            path.parent().ok_or("Settings parent missing")?.to_owned(),
        ))
    }
}
