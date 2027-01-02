//! Standalone deployment selection and process-scoped connection settings.
use super::*;
use std::collections::BTreeSet;

pub enum Deployment {
    Openbis(Box<Config>),
    Standalone(Box<Standalone>),
}
impl Deployment {
    pub fn load_for(role: ProcessRole, input: ConfigInput) -> Result<Self, ConfigError> {
        let r = Resolved::read(&input)?;
        match r.text("installation.mode")?.as_str() {
            "openbis" if role == ProcessRole::Enroll => {
                Err(r.error("installation.mode", "standalone_required"))
            }
            "openbis" => Ok(Self::Openbis(Box::new(Config::legacy(role, input, r)?))),
            "standalone" => Ok(Self::Standalone(Box::new(Standalone::load(
                role, input, r,
            )?))),
            _ => Err(r.error("installation.mode", "unknown_mode")),
        }
    }
    pub fn redacted_json(&self) -> serde_json::Value {
        match self {
            Self::Openbis(c) => c.redacted_json(),
            Self::Standalone(c) => serde_json::json!({
                "installation":{"mode":"standalone","write_admission":c.writes},
                "standalone":{"database_name":c.reader.database(),"administrator_configured":c.admin.is_some(),"writer_configured":c.writer_role.is_some(),"attachment_only":c.expected.is_some()},
                "control":{"database_name":c.control.url.database()},
                "http":c.http,"sources":c.sources
            }),
        }
    }
}

pub struct Standalone {
    pub http: HttpSettings,
    pub assets: Option<PathBuf>,
    pub bootstrap: UiBootstrap,
    pub control: ControlSettings,
    pub reader: SecretUrl,
    pub worker: WorkerSettings,
    pub setup: Option<Setup>,
    pub expected: Option<String>,
    pub roots: Vec<PathBuf>,
    pub writes: bool,
    pub writer_role: Option<String>,
    pub admin: Option<(String, String)>,
    pub providers: Option<crate::auth::settings::AuthConfig>,
    pub enrollment_owner: Option<SecretUrl>,
    sources: BTreeMap<String, String>,
}

pub struct Setup {
    pub maintenance: SecretUrl,
    pub control_owner: Option<SecretUrl>,
    pub research_owner: Option<SecretUrl>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
}
fn database(r: &Resolved, key: &str) -> Result<String, ConfigError> {
    let name = r.text(key)?;
    if !identifier(&name)
        || matches!(name.as_str(), "postgres" | "template0" | "template1")
        || name.starts_with("pg_")
    {
        return Err(r.error(key, "invalid_database_name"));
    }
    Ok(name)
}
// Resolve transport options once. Require an explicit login and database,
// and reject URL query fields which would silently replace a target.
fn explicit_endpoint(secret: &SecretUrl) -> bool {
    let Ok(url) = url::Url::parse(secret.expose()) else {
        return false;
    };
    if url.fragment().is_some()
        || url.username().is_empty()
        || url.path().strip_prefix('/') != Some(secret.database())
    {
        return false;
    }
    let mut keys = BTreeSet::new();
    for (key, value) in url.query_pairs() {
        if !keys.insert(key.to_ascii_lowercase()) {
            return false;
        }
        match key.as_ref() {
            "host"
                if value.starts_with('/') && matches!(url.host_str(), None | Some("localhost")) => {
            }
            "sslmode" | "sslrootcert" | "sslcert" | "sslkey" | "application_name" => {}
            _ => return false,
        }
    }
    true
}
fn same_server(a: &SecretUrl, b: &SecretUrl) -> bool {
    a.options.get_host() == b.options.get_host()
        && a.options.get_port() == b.options.get_port()
        && a.options.get_socket() == b.options.get_socket()
}
impl Standalone {
    fn load(role: ProcessRole, input: ConfigInput, r: Resolved) -> Result<Self, ConfigError> {
        for (k, v) in &r.sources {
            if v != "default"
                && (k.starts_with("legacy.")
                    || k.starts_with("search.")
                    || matches!(
                        k.as_str(),
                        "installation.profile_id"
                            | "installation.manifest"
                            | "storage.committed_root"
                            | "resources.catalog_root"
                    ))
            {
                return Err(r.error(k, "native_setting_in_standalone_mode"));
            }
        }
        let optional = |key: &str| r.values.contains_key(key).then(|| r.text(key)).transpose();
        let mut names = BTreeSet::new();
        for key in [
            "control.url_env",
            "standalone.read_url_env",
            "standalone.bootstrap_url_env",
            "standalone.owner_url_env",
            "standalone.control_owner_url_env",
            "worker.mutation_url_env",
        ] {
            if let Some(name) = optional(key)?
                && (!identifier(&name)
                    || !names.insert(name.clone())
                    || SETTINGS.iter().any(|s| environment_name(s.key) == name))
            {
                return Err(r.error(key, "invalid_or_duplicate_secret_source"));
            }
        }
        let providers = r.optional_path("auth.providers_file")?;
        let auth = providers
            .as_ref()
            .map(|p| {
                crate::auth::settings::AuthConfig::standalone(
                    p,
                    &input.environment,
                    role == ProcessRole::Serve,
                )
                .map_err(|_| r.error("auth.providers_file", "invalid_provider_configuration"))
            })
            .transpose()?;
        if let Some(config) = &auth {
            for name in &config.secret_sources {
                if !names.insert(name.clone())
                    || SETTINGS.iter().any(|s| environment_name(s.key) == *name)
                {
                    return Err(r.error("auth.providers_file", "duplicate_secret_source"));
                }
            }
        }
        for k in input
            .environment
            .keys()
            .filter(|n| n.starts_with("OPENMIS_"))
        {
            if !names.contains(k) && !SETTINGS.iter().any(|s| environment_name(s.key) == *k) {
                return Err(ConfigError::new(k, "environment", "unknown_key"));
            }
        }
        let research = database(&r, "standalone.database_name")?;
        let control = database(&r, "control.database_name")?;
        let maint = optional("standalone.maintenance_database")?;
        if research == control
            || maint.as_ref().is_some_and(|n| {
                !identifier(n)
                    || *n == control
                    || *n == research
                    || matches!(n.as_str(), "template0" | "template1")
            })
        {
            return Err(r.error("standalone.database_name", "invalid_or_overlapping_targets"));
        }
        let expected = optional("standalone.expected_installation_id")?;
        if expected
            .as_ref()
            .is_some_and(|x| x.trim() != x || x.len() > 512)
        {
            return Err(r.error("standalone.expected_installation_id", "invalid_id"));
        }
        let admin = match (
            optional("standalone.admin_provider")?,
            optional("standalone.admin_subject")?,
        ) {
            (Some(p), Some(s))
                if s.len() <= 4096
                    && auth
                        .as_ref()
                        .is_some_and(|a| a.providers.iter().any(|v| v.id == p)) =>
            {
                Some((p, s))
            }
            (None, None) => None,
            _ => return Err(r.error("standalone.admin_provider", "provider_and_subject_required")),
        };
        let writes = r.values["installation.write_admission"]
            .as_bool()
            .ok_or_else(|| r.error("installation.write_admission", "expected_boolean"))?;
        let writer_role = optional("standalone.writer_role")?;
        if writer_role
            .as_ref()
            .is_some_and(|v| !identifier(v) || admin.is_none())
            || (writes && writer_role.is_none())
        {
            return Err(r.error(
                "standalone.writer_role",
                "writer_and_administrator_required",
            ));
        }
        let assets = r.optional_path("resources.static_assets_root")?;
        let bootstrap = UiBootstrap::new(
            r.text("resources.api_base")?,
            r.text("resources.login_redirect_path")?,
            r.values["resources.allow_loopback_http"]
                .as_bool()
                .ok_or_else(|| r.error("resources.allow_loopback_http", "expected_boolean"))?,
        )
        .map_err(|code| r.error("resources", code))?;
        let mut roots = Vec::new();
        for key in [
            "storage.state_root",
            "storage.cache_root",
            "storage.temporary_root",
            "storage.staging_root",
            "storage.log_root",
        ] {
            if key == "storage.log_root" && !r.values.contains_key(key) {
                continue;
            }
            let path = paths::standalone_root(&r.path(key)?, key)?;
            if roots
                .iter()
                .any(|other: &PathBuf| other.starts_with(&path) || path.starts_with(other))
                || input
                    .file
                    .iter()
                    .chain(providers.iter())
                    .any(|p| p.starts_with(&path))
                || assets
                    .as_ref()
                    .is_some_and(|p| p.starts_with(&path) || path.starts_with(p))
            {
                return Err(r.error(key, "unsafe_root_overlap"));
            }
            roots.push(path);
        }
        let reader = r.secret("standalone.read_url_env", &input.environment)?;
        if !explicit_endpoint(&reader)
            || reader.database() != research
            || reader.options.get_options().is_some()
            || !identifier(reader.role())
        {
            return Err(r.error("standalone.read_url_env", "invalid_reader"));
        }
        let mut roles = BTreeSet::from([reader.role().to_owned()]);
        let mut endpoint = |key: &str, name: &str| -> Result<SecretUrl, ConfigError> {
            let url = r.secret(key, &input.environment)?;
            if !explicit_endpoint(&url)
                || url.database() != name
                || !same_server(&reader, &url)
                || !identifier(url.role())
                || url.options.get_options().is_some()
                || !roles.insert(url.role().to_owned())
            {
                return Err(r.error(key, "endpoint_or_role_mismatch"));
            }
            Ok(url)
        };
        let control_url = endpoint("control.url_env", &control)?;
        let mut supplied = |key: &str, name: &str| -> Result<Option<SecretUrl>, ConfigError> {
            if let Some(env) = optional(key)?
                && input.environment.contains_key(&env)
            {
                return endpoint(key, name).map(Some);
            }
            Ok(None)
        };
        let setup = if matches!(role, ProcessRole::Serve | ProcessRole::Check)
            && expected.is_none()
            && !roots[0]
                .join("installation.json")
                .try_exists()
                .map_err(|_| r.error("storage.state_root", "unreadable_binding"))?
        {
            if let Some(maintenance) = supplied(
                "standalone.bootstrap_url_env",
                maint.as_deref().unwrap_or(""),
            )? {
                Some(Setup {
                    maintenance,
                    control_owner: supplied("standalone.control_owner_url_env", &control)?,
                    research_owner: supplied("standalone.owner_url_env", &research)?,
                })
            } else {
                None
            }
        } else {
            None
        };
        let enrollment_owner = if role == ProcessRole::Enroll {
            if expected.is_none() || admin.is_none() || writes {
                return Err(r.error(
                    "standalone.expected_installation_id",
                    "offline_enrollment_requires_pin_admin_and_disabled_writes",
                ));
            }
            Some(endpoint("standalone.owner_url_env", &research)?)
        } else {
            None
        };
        let mutation = if role == ProcessRole::Worker && writes {
            let url = endpoint("worker.mutation_url_env", &research)?;
            if Some(url.role()) != writer_role.as_deref() {
                return Err(r.error("worker.mutation_url_env", "writer_role_mismatch"));
            }
            Some(url)
        } else {
            None
        };
        Ok(Self {
            assets,
            bootstrap,
            http: http(&r)?,
            worker: worker(&r, mutation)?,
            control: ControlSettings {
                url_env: r.text("control.url_env")?,
                database_name: control,
                max_connections: r.number("control.max_connections", 1024)?,
                url: control_url,
            },
            reader,
            roots,
            expected,
            setup,
            admin,
            providers: auth,
            enrollment_owner,
            writes,
            writer_role,
            sources: r.sources,
        })
    }
}
