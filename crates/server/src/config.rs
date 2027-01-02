//! One resolution path: defaults < selected file < documented environment < explicit options.
//! No configuration discovery or mutable global settings; entry points supply inputs.

pub mod paths;
pub mod standalone;
pub use standalone::{Deployment, Standalone};
mod ui;
pub use ui::UiBootstrap;

use serde::Serialize;
use sqlx::postgres::PgConnectOptions;
use std::{
    collections::BTreeMap,
    fmt, fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Default)]
pub struct ConfigInput {
    pub file: Option<PathBuf>,
    pub base: Option<PathBuf>,
    pub environment: BTreeMap<String, String>,
    pub overrides: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRole {
    Serve,
    Worker,
    Enroll,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub setting: String,
    pub source: String,
    pub code: &'static str,
}
impl ConfigError {
    fn new(setting: impl Into<String>, source: impl Into<String>, code: &'static str) -> Self {
        Self {
            setting: setting.into(),
            source: source.into(),
            code,
        }
    }
}
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Configuration {}: {} ({})",
            self.setting, self.code, self.source
        )
    }
}
impl std::error::Error for ConfigError {}

#[derive(Clone)]
pub struct SecretUrl {
    value: String,
    options: PgConnectOptions,
}
impl fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED_DATABASE_URL]")
    }
}
impl SecretUrl {
    fn parse(value: &str, setting: &str, source: &str) -> Result<Self, ConfigError> {
        let error = || ConfigError::new(setting, source, "invalid_database_endpoint");
        let url = url::Url::parse(value).map_err(|_| error())?;
        if !["postgres", "postgresql"].contains(&url.scheme())
            || (url.host_str().is_none()
                && !url
                    .query_pairs()
                    .any(|(key, value)| key == "host" && !value.is_empty()))
            || (url.username().is_empty()
                && !url
                    .query_pairs()
                    .any(|(key, value)| key == "user" && !value.is_empty()))
        {
            return Err(error());
        }
        let options = PgConnectOptions::from_str(value).map_err(|_| error())?;
        if options.get_database().is_none_or(str::is_empty) {
            return Err(error());
        }
        Ok(Self {
            value: value.into(),
            options,
        })
    }
    pub fn expose(&self) -> &str {
        &self.value
    }
    pub fn options(&self) -> PgConnectOptions {
        self.options.clone()
    }
    pub fn role(&self) -> &str {
        self.options.get_username()
    }
    pub fn database(&self) -> &str {
        self.options
            .get_database()
            .expect("validated explicit database")
    }
    fn same_database(&self, other: &Self) -> bool {
        self.options.get_host() == other.options.get_host()
            && self.options.get_port() == other.options.get_port()
            && self.database() == other.database()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallationSettings {
    pub profile_id: String,
    pub manifest: PathBuf,
    pub write_admission: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct HttpSettings {
    pub bind: SocketAddr,
    pub active_requests: usize,
    pub file_streams: usize,
    pub request_timeout_seconds: u64,
    pub max_request_bytes: usize,
}
#[derive(Debug, Clone, Serialize)]
pub struct LegacySettings {
    pub read_url_env: String,
    pub max_connections: u32,
    #[serde(skip)]
    pub read_url: SecretUrl,
}
#[derive(Debug, Clone, Serialize)]
pub struct ControlSettings {
    pub url_env: String,
    pub database_name: String,
    pub max_connections: u32,
    #[serde(skip)]
    pub url: SecretUrl,
}
#[derive(Debug, Clone, Serialize)]
pub struct WorkerSettings {
    pub mutation_url_env: String,
    pub max_connections: u32,
    pub max_concurrent_jobs: usize,
    pub max_pending_jobs: u32,
    pub max_running_jobs: u32,
    pub lease_seconds: u32,
    pub heartbeat_interval_seconds: u32,
    pub poll_interval_ms: u32,
    pub max_job_seconds: u32,
    pub shutdown_grace_seconds: u32,
    #[serde(skip)]
    pub mutation_url: Option<SecretUrl>,
}
#[derive(Debug, Clone, Serialize)]
pub struct StorageSettings {
    pub committed_root: PathBuf,
    pub state_root: PathBuf,
    pub staging_root: PathBuf,
    pub cache_root: PathBuf,
    pub temporary_root: PathBuf,
    pub log_root: Option<PathBuf>,
    pub chunk_bytes: usize,
    pub max_payload_buffer_bytes: usize,
}
#[derive(Debug, Clone, Serialize)]
pub struct ResourceSettings {
    pub catalog_root: Option<PathBuf>,
    pub static_assets_root: Option<PathBuf>,
    #[serde(flatten)]
    pub bootstrap: UiBootstrap,
}
#[derive(Debug, Clone, Serialize)]
pub struct AuthenticationSettings {
    pub providers_file: Option<PathBuf>,
}
#[derive(Debug, Clone, Serialize)]
pub struct SearchSettings {
    pub batch_size: u16,
    pub lease_seconds: u32,
    pub poll_interval_ms: u32,
    pub max_scan: usize,
    pub max_native_bytes: usize,
    pub max_response_bytes: usize,
    pub deadline_seconds: u64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Config {
    pub installation: InstallationSettings,
    pub http: HttpSettings,
    pub legacy: LegacySettings,
    pub control: ControlSettings,
    pub worker: WorkerSettings,
    pub storage: StorageSettings,
    pub resources: ResourceSettings,
    pub auth: AuthenticationSettings,
    pub search: SearchSettings,
    #[serde(skip)]
    pub auth_config: Option<crate::auth::settings::AuthConfig>,
    pub sources: BTreeMap<String, String>,
    pub path_base: Option<PathBuf>,
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Integer,
    Boolean,
}
struct Setting {
    key: &'static str,
    kind: Kind,
    default: Option<&'static str>,
}
// Only portable limits and secret-source names default. Endpoints/roots are explicit.
const SETTINGS: &[Setting] = &[
    Setting {
        key: "installation.mode",
        kind: Kind::Text,
        default: Some("openbis"),
    },
    Setting {
        key: "standalone.maintenance_database",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.database_name",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.read_url_env",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.bootstrap_url_env",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.owner_url_env",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.control_owner_url_env",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.writer_role",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.expected_installation_id",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.admin_provider",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "standalone.admin_subject",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "search.batch_size",
        kind: Kind::Integer,
        default: Some("32"),
    },
    Setting {
        key: "search.lease_seconds",
        kind: Kind::Integer,
        default: Some("120"),
    },
    Setting {
        key: "search.poll_interval_ms",
        kind: Kind::Integer,
        default: Some("1000"),
    },
    Setting {
        key: "search.max_scan",
        kind: Kind::Integer,
        default: Some("8192"),
    },
    Setting {
        key: "search.max_native_bytes",
        kind: Kind::Integer,
        default: Some("8388608"),
    },
    Setting {
        key: "search.max_response_bytes",
        kind: Kind::Integer,
        default: Some("8388608"),
    },
    Setting {
        key: "search.deadline_seconds",
        kind: Kind::Integer,
        default: Some("30"),
    },
    Setting {
        key: "installation.profile_id",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "installation.manifest",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "installation.write_admission",
        kind: Kind::Boolean,
        default: Some("false"),
    },
    Setting {
        key: "http.bind",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "http.active_requests",
        kind: Kind::Integer,
        default: Some("128"),
    },
    Setting {
        key: "http.file_streams",
        kind: Kind::Integer,
        default: Some("16"),
    },
    Setting {
        key: "http.request_timeout_seconds",
        kind: Kind::Integer,
        default: Some("30"),
    },
    Setting {
        key: "http.max_request_bytes",
        kind: Kind::Integer,
        default: Some("16777216"),
    },
    Setting {
        key: "legacy.read_url_env",
        kind: Kind::Text,
        default: Some("OPENMIS_LEGACY_READ_DATABASE_URL"),
    },
    Setting {
        key: "legacy.max_connections",
        kind: Kind::Integer,
        default: Some("12"),
    },
    Setting {
        key: "control.url_env",
        kind: Kind::Text,
        default: Some("OPENMIS_CONTROL_DATABASE_URL"),
    },
    Setting {
        key: "control.database_name",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "control.max_connections",
        kind: Kind::Integer,
        default: Some("8"),
    },
    Setting {
        key: "worker.mutation_url_env",
        kind: Kind::Text,
        default: Some("OPENMIS_WORKER_DATABASE_URL"),
    },
    Setting {
        key: "worker.max_connections",
        kind: Kind::Integer,
        default: Some("8"),
    },
    Setting {
        key: "worker.max_concurrent_jobs",
        kind: Kind::Integer,
        default: Some("8"),
    },
    Setting {
        key: "worker.max_pending_jobs",
        kind: Kind::Integer,
        default: Some("1024"),
    },
    Setting {
        key: "worker.max_running_jobs",
        kind: Kind::Integer,
        default: Some("64"),
    },
    Setting {
        key: "worker.lease_seconds",
        kind: Kind::Integer,
        default: Some("30"),
    },
    Setting {
        key: "worker.heartbeat_interval_seconds",
        kind: Kind::Integer,
        default: Some("10"),
    },
    Setting {
        key: "worker.poll_interval_ms",
        kind: Kind::Integer,
        default: Some("100"),
    },
    Setting {
        key: "worker.max_job_seconds",
        kind: Kind::Integer,
        default: Some("300"),
    },
    Setting {
        key: "worker.shutdown_grace_seconds",
        kind: Kind::Integer,
        default: Some("30"),
    },
    Setting {
        key: "storage.committed_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.state_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.staging_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.cache_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.temporary_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.log_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "storage.chunk_bytes",
        kind: Kind::Integer,
        default: Some("8388608"),
    },
    Setting {
        key: "storage.max_payload_buffer_bytes",
        kind: Kind::Integer,
        default: Some("16777216"),
    },
    Setting {
        key: "resources.catalog_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "resources.static_assets_root",
        kind: Kind::Text,
        default: None,
    },
    Setting {
        key: "resources.api_base",
        kind: Kind::Text,
        default: Some("/api/v1/"),
    },
    Setting {
        key: "resources.login_redirect_path",
        kind: Kind::Text,
        default: Some("/login/callback"),
    },
    Setting {
        key: "resources.allow_loopback_http",
        kind: Kind::Boolean,
        default: Some("false"),
    },
    Setting {
        key: "auth.providers_file",
        kind: Kind::Text,
        default: None,
    },
];
fn environment_name(key: &str) -> String {
    format!("OPENMIS_{}", key.replace('.', "_").to_ascii_uppercase())
}
fn spec(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|setting| setting.key == key)
}

fn parse_override(key: &str, value: &str, source: &str) -> Result<toml::Value, ConfigError> {
    let kind = spec(key)
        .ok_or_else(|| ConfigError::new(key, source, "unknown_key"))?
        .kind;
    match kind {
        Kind::Text => Ok(toml::Value::String(value.into())),
        Kind::Integer => value
            .parse::<i64>()
            .map(toml::Value::Integer)
            .map_err(|_| ConfigError::new(key, source, "expected_integer")),
        Kind::Boolean => value
            .parse::<bool>()
            .map(toml::Value::Boolean)
            .map_err(|_| ConfigError::new(key, source, "expected_boolean")),
    }
}
fn flatten(
    value: &toml::Value,
    prefix: &str,
    output: &mut BTreeMap<String, toml::Value>,
) -> Result<(), ConfigError> {
    if let Some(table) = value.as_table() {
        for (name, value) in table {
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            if !SETTINGS
                .iter()
                .any(|s| s.key == key || s.key.starts_with(&format!("{key}.")))
            {
                return Err(ConfigError::new(key, "file", "unknown_key"));
            }
            flatten(value, &key, output)?;
        }
    } else {
        let setting =
            spec(prefix).ok_or_else(|| ConfigError::new(prefix, "file", "unknown_key"))?;
        let valid = match setting.kind {
            Kind::Text => value.is_str(),
            Kind::Integer => value.is_integer(),
            Kind::Boolean => value.is_bool(),
        };
        if !valid {
            return Err(ConfigError::new(prefix, "file", "invalid_type"));
        }
        output.insert(prefix.into(), value.clone());
    }
    Ok(())
}
struct Resolved {
    values: BTreeMap<String, toml::Value>,
    sources: BTreeMap<String, String>,
    base: Option<PathBuf>,
}
impl Resolved {
    fn error(&self, key: &str, code: &'static str) -> ConfigError {
        ConfigError::new(
            key,
            self.sources.get(key).map_or("required", String::as_str),
            code,
        )
    }
    fn text(&self, key: &str) -> Result<String, ConfigError> {
        self.values
            .get(key)
            .and_then(toml::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| self.error(key, "missing_or_empty"))
    }
    fn number<T: TryFrom<u64>>(&self, key: &str, max: u64) -> Result<T, ConfigError> {
        let value = self
            .values
            .get(key)
            .and_then(toml::Value::as_integer)
            .filter(|v| *v > 0 && (*v as u64) <= max)
            .ok_or_else(|| self.error(key, "limit_out_of_range"))? as u64;
        T::try_from(value).map_err(|_| self.error(key, "limit_out_of_range"))
    }
    fn path(&self, key: &str) -> Result<PathBuf, ConfigError> {
        let value = PathBuf::from(self.text(key)?);
        if value.is_absolute() {
            Ok(value)
        } else {
            self.base
                .as_ref()
                .map(|base| base.join(value))
                .ok_or_else(|| self.error(key, "relative_path_requires_explicit_base"))
        }
    }
    fn optional_path(&self, key: &str) -> Result<Option<PathBuf>, ConfigError> {
        self.values
            .contains_key(key)
            .then(|| self.path(key))
            .transpose()
    }
    fn secret(
        &self,
        key: &str,
        environment: &BTreeMap<String, String>,
    ) -> Result<SecretUrl, ConfigError> {
        let name = self.text(key)?;
        let value = environment
            .get(&name)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ConfigError::new(key, format!("environment:{name}"), "missing_secret")
            })?;
        SecretUrl::parse(value, key, &format!("environment:{name}"))
    }
}

impl Config {
    pub fn load(input: ConfigInput) -> Result<Self, ConfigError> {
        Self::load_for(ProcessRole::Check, input)
    }
    pub fn load_for(role: ProcessRole, input: ConfigInput) -> Result<Self, ConfigError> {
        let resolved = Resolved::read(&input)?;
        Self::legacy(role, input, resolved)
    }
    fn legacy(
        role: ProcessRole,
        input: ConfigInput,
        resolved: Resolved,
    ) -> Result<Self, ConfigError> {
        if resolved.text("installation.mode")? != "openbis"
            || resolved.values.keys().any(|k| k.starts_with("standalone."))
        {
            return Err(resolved.error("installation.mode", "invalid_or_mixed_mode"));
        }
        let secret_names = [
            resolved.text("legacy.read_url_env")?,
            resolved.text("control.url_env")?,
            resolved.text("worker.mutation_url_env")?,
        ];
        if secret_names[0] == secret_names[1]
            || secret_names[0] == secret_names[2]
            || secret_names[1] == secret_names[2]
        {
            return Err(ConfigError::new(
                "database_secret_sources",
                "configuration",
                "distinct_sources_required",
            ));
        }
        let auth_file = resolved.optional_path("auth.providers_file")?;
        let auth_config = auth_file
            .as_ref()
            .map(|file| {
                crate::auth::settings::AuthConfig::load(
                    file,
                    &input.environment,
                    role != ProcessRole::Worker,
                )
                .map_err(|_| {
                    resolved.error(
                        "auth.providers_file",
                        "invalid_authentication_configuration",
                    )
                })
            })
            .transpose()?;
        if auth_config.as_ref().is_some_and(|auth| {
            auth.secret_sources
                .iter()
                .any(|name| secret_names.contains(name))
        }) {
            return Err(resolved.error(
                "auth.providers_file",
                "authentication_and_database_secret_sources_must_differ",
            ));
        }
        for name in input
            .environment
            .keys()
            .filter(|n| n.starts_with("OPENMIS_"))
        {
            if !SETTINGS.iter().any(|s| environment_name(s.key) == *name)
                && !secret_names.contains(name)
                && !auth_config
                    .as_ref()
                    .is_some_and(|auth| auth.secret_sources.contains(name))
                && !["OPENMIS_FIXTURE_CONFIG", "OPENMIS_FIXTURE_MANIFEST"].contains(&name.as_str())
            {
                return Err(ConfigError::new(name, "environment", "unknown_key"));
            }
        }
        let read_url = resolved.secret("legacy.read_url_env", &input.environment)?;
        let control_url = resolved.secret("control.url_env", &input.environment)?;
        let mutation_url = if role == ProcessRole::Serve {
            None
        } else {
            Some(resolved.secret("worker.mutation_url_env", &input.environment)?)
        };
        if control_url.database() != resolved.text("control.database_name")? {
            return Err(resolved.error("control.database_name", "endpoint_database_mismatch"));
        }
        if control_url.same_database(&read_url)
            || mutation_url
                .as_ref()
                .is_some_and(|url| url.same_database(&control_url))
        {
            return Err(resolved.error("control.url_env", "legacy_and_control_must_be_separate"));
        }
        if mutation_url
            .as_ref()
            .is_some_and(|url| url.same_database(&read_url) && url.role() == read_url.role())
        {
            return Err(resolved.error(
                "worker.mutation_url_env",
                "reader_and_writer_roles_must_differ",
            ));
        }
        let write_admission = resolved.values["installation.write_admission"]
            .as_bool()
            .ok_or_else(|| resolved.error("installation.write_admission", "expected_boolean"))?;
        if write_admission {
            return Err(resolved.error(
                "installation.write_admission",
                "write_admission_requires_verified_fencing",
            ));
        }
        let mut config = Self {
            search: SearchSettings {
                batch_size: resolved.number("search.batch_size", 256)?,
                lease_seconds: resolved.number("search.lease_seconds", 300)?,
                poll_interval_ms: resolved.number("search.poll_interval_ms", 60_000)?,
                max_scan: resolved.number("search.max_scan", 65536)?,
                max_native_bytes: resolved.number("search.max_native_bytes", 64 * 1024 * 1024)?,
                max_response_bytes: resolved
                    .number("search.max_response_bytes", 8 * 1024 * 1024)?,
                deadline_seconds: resolved.number("search.deadline_seconds", 60)?,
            },
            installation: InstallationSettings {
                profile_id: resolved.text("installation.profile_id")?,
                manifest: resolved.path("installation.manifest")?,
                write_admission,
            },
            http: http(&resolved)?,
            legacy: LegacySettings {
                read_url_env: secret_names[0].clone(),
                max_connections: resolved.number("legacy.max_connections", 1024)?,
                read_url,
            },
            control: ControlSettings {
                url_env: secret_names[1].clone(),
                database_name: resolved.text("control.database_name")?,
                max_connections: resolved.number("control.max_connections", 1024)?,
                url: control_url,
            },
            worker: worker(&resolved, mutation_url)?,
            storage: StorageSettings {
                committed_root: resolved.path("storage.committed_root")?,
                state_root: resolved.path("storage.state_root")?,
                staging_root: resolved.path("storage.staging_root")?,
                cache_root: resolved.path("storage.cache_root")?,
                temporary_root: resolved.path("storage.temporary_root")?,
                log_root: resolved.optional_path("storage.log_root")?,
                chunk_bytes: resolved.number("storage.chunk_bytes", 1073741824)?,
                max_payload_buffer_bytes: resolved
                    .number("storage.max_payload_buffer_bytes", 2147483648)?,
            },
            resources: ResourceSettings {
                catalog_root: resolved.optional_path("resources.catalog_root")?,
                static_assets_root: resolved.optional_path("resources.static_assets_root")?,
                bootstrap: UiBootstrap::new(
                    resolved.text("resources.api_base")?,
                    resolved.text("resources.login_redirect_path")?,
                    resolved.values["resources.allow_loopback_http"]
                        .as_bool()
                        .ok_or_else(|| {
                            resolved.error("resources.allow_loopback_http", "expected_boolean")
                        })?,
                )
                .map_err(|code| resolved.error("resources", code))?,
            },
            auth: AuthenticationSettings {
                providers_file: auth_file,
            },
            auth_config,
            sources: resolved.sources.clone(),
            path_base: resolved.base.clone(),
        };
        if config.search.lease_seconds < 3 * config.search.deadline_seconds as u32 {
            return Err(resolved.error("search.lease_seconds", "must_cover_three_search_deadlines"));
        }
        if config.search.max_scan < 201 {
            return Err(resolved.error("search.max_scan", "must_cover_maximum_page_and_lookahead"));
        }
        for (key, value) in [
            ("search.max_native_bytes", config.search.max_native_bytes),
            (
                "search.max_response_bytes",
                config.search.max_response_bytes,
            ),
        ] {
            if value < 1024 {
                return Err(resolved.error(key, "minimum_1024_bytes"));
            }
        }
        if config.storage.chunk_bytes > config.storage.max_payload_buffer_bytes {
            return Err(resolved.error("storage.chunk_bytes", "exceeds_payload_buffer"));
        }
        if config.storage.chunk_bytes != 8_388_608 {
            return Err(resolved.error("storage.chunk_bytes", "unsupported_protocol_chunk_size"));
        }
        paths::validate_roots(&mut config, input.file.as_deref())?;
        Ok(config)
    }
    pub fn redacted_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("configuration contains only serializable settings")
    }
}

impl Resolved {
    fn read(input: &ConfigInput) -> Result<Self, ConfigError> {
        let base = if let Some(file) = &input.file {
            if !file.is_absolute() {
                return Err(ConfigError::new(
                    "config",
                    "option",
                    "absolute_config_path_required",
                ));
            }
            file.parent().map(Path::to_path_buf)
        } else {
            if input.base.as_ref().is_some_and(|p| !p.is_absolute()) {
                return Err(ConfigError::new("base", "option", "absolute_base_required"));
            }
            input.base.clone()
        };
        if let Some(base) = &base
            && !base.is_dir()
        {
            return Err(ConfigError::new(
                "base",
                "option_or_file",
                "directory_missing",
            ));
        }
        let mut resolved = Resolved {
            values: BTreeMap::new(),
            sources: BTreeMap::new(),
            base,
        };
        for setting in SETTINGS {
            if let Some(value) = setting.default {
                resolved.values.insert(
                    setting.key.into(),
                    parse_override(setting.key, value, "default")?,
                );
                resolved
                    .sources
                    .insert(setting.key.into(), "default".into());
            }
        }
        if let Some(file) = &input.file {
            let text = fs::read_to_string(file)
                .map_err(|_| ConfigError::new("config", "file", "unreadable_file"))?;
            let value = toml::from_str::<toml::Value>(&text)
                .map_err(|_| ConfigError::new("config", "file", "malformed_toml"))?;
            let mut values = BTreeMap::new();
            flatten(&value, "", &mut values)?;
            for (key, value) in values {
                resolved.sources.insert(key.clone(), "file".into());
                resolved.values.insert(key, value);
            }
        }
        for setting in SETTINGS {
            let name = environment_name(setting.key);
            if let Some(value) = input.environment.get(&name) {
                resolved.values.insert(
                    setting.key.into(),
                    parse_override(setting.key, value, &format!("environment:{name}"))?,
                );
                resolved
                    .sources
                    .insert(setting.key.into(), format!("environment:{name}"));
            }
        }
        for (key, value) in &input.overrides {
            resolved
                .values
                .insert(key.clone(), parse_override(key, value, "option")?);
            resolved.sources.insert(key.clone(), "option".into());
        }
        Ok(resolved)
    }
}
fn http(resolved: &Resolved) -> Result<HttpSettings, ConfigError> {
    let settings = HttpSettings {
        bind: resolved
            .text("http.bind")?
            .parse()
            .map_err(|_| resolved.error("http.bind", "invalid_listen_address"))?,
        active_requests: resolved.number("http.active_requests", 65536)?,
        file_streams: resolved.number("http.file_streams", 4096)?,
        request_timeout_seconds: resolved.number("http.request_timeout_seconds", 3600)?,
        max_request_bytes: resolved.number("http.max_request_bytes", 1073741824)?,
    };
    if settings.file_streams > settings.active_requests {
        return Err(resolved.error("http.file_streams", "exceeds_active_requests"));
    }
    Ok(settings)
}
fn worker(
    resolved: &Resolved,
    mutation_url: Option<SecretUrl>,
) -> Result<WorkerSettings, ConfigError> {
    let lease_seconds: u32 = resolved.number("worker.lease_seconds", 3600)?;
    let heartbeat_interval_seconds: u32 =
        resolved.number("worker.heartbeat_interval_seconds", 1200)?;
    if heartbeat_interval_seconds > lease_seconds / 3 {
        return Err(resolved.error(
            "worker.heartbeat_interval_seconds",
            "heartbeat_must_fit_three_times_in_lease",
        ));
    }
    let settings = WorkerSettings {
        mutation_url_env: resolved.text("worker.mutation_url_env")?,
        max_connections: resolved.number("worker.max_connections", 1024)?,
        max_concurrent_jobs: resolved.number("worker.max_concurrent_jobs", 64)?,
        max_pending_jobs: resolved.number("worker.max_pending_jobs", 1_000_000)?,
        max_running_jobs: resolved.number("worker.max_running_jobs", 4096)?,
        lease_seconds,
        heartbeat_interval_seconds,
        poll_interval_ms: resolved.number("worker.poll_interval_ms", 60_000)?,
        max_job_seconds: resolved.number("worker.max_job_seconds", 86_400)?,
        shutdown_grace_seconds: resolved.number("worker.shutdown_grace_seconds", 3600)?,
        mutation_url,
    };
    Ok(settings)
}
