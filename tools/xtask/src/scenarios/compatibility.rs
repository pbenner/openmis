//! Measured native fixture work. Output is observation, never self-certification.
mod assess;
mod files;
mod mutations;
mod public;
mod reads;
use openmis_coordination::control::{ControlStore, DatabaseConfig};
pub(crate) use public::run;
pub(crate) use public::run_handover;
use serde::Deserialize;
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    fs::OpenOptions,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connection {
    url_file: PathBuf,
    database: String,
    role: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    control: Connection,
    migration: Option<Connection>,
    main: Connection,
    installation: String,
    actor: String,
    output: Option<PathBuf>,
    storage: Option<files::Settings>,
    mutation: Option<mutations::Settings>,
    assessment: Option<assess::Settings>,
    project_level_authorization: Option<bool>,
    access: Option<reads::AccessRequest>,
}
impl Connection {
    fn endpoint(&self, base: &Path) -> Result<String, String> {
        let path = crate::fencing::path(base, &self.url_file)?;
        let endpoint = crate::fencing::private_text(&path, 16_384)?;
        let endpoint = endpoint.trim().to_owned();
        // This checks the declared database/role without putting a URL in errors.
        self.control_config(endpoint.clone())?;
        Ok(endpoint)
    }
    fn control_config(&self, endpoint: String) -> Result<DatabaseConfig, String> {
        DatabaseConfig::new(endpoint, self.database.clone(), self.role.clone(), 4)
            .map_err(|e| e.to_string())
    }
    async fn pool(&self, base: &Path) -> Result<PgPool, String> {
        let options: PgConnectOptions = self
            .endpoint(base)?
            .parse()
            .map_err(|_| "Invalid native endpoint")?;
        PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options.disable_statement_logging())
            .await
            .map_err(|_| "Native fixture connection unavailable".into())
    }
}
pub fn worker(path: &Path, action: &str) -> Result<(), String> {
    if !path.is_absolute()
        || !matches!(
            action,
            "initialize" | "snapshot" | "bind-storage" | "mutate" | "assess" | "access"
        )
    {
        return Err(
            "Explicit absolute fixture settings and a supported action are required".into(),
        );
    }
    let path = path
        .canonicalize()
        .map_err(|_| "Fixture settings unavailable")?;
    let base = path.parent().ok_or("Settings parent missing")?;
    let config: Settings = serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
        .map_err(|_| "Invalid fixture settings")?;
    if config.installation.is_empty()
        || config.actor.is_empty()
        || config
            .output
            .as_ref()
            .is_some_and(|p| !p.is_absolute() || p.exists())
        || (config.output.is_none() && action != "mutate")
    {
        return Err(
            "Explicit fixture identity, principal and fresh absolute output are required".into(),
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start fixture runtime")?;
    let value:Value=runtime.block_on(async {
        if action=="assess" {
            return assess::evaluate(config.assessment.as_ref().ok_or("Assessment bindings required")?,base).await;
        }
        let control=config.control.control_config(config.control.endpoint(base)?)?;
        if action=="initialize" {
            let migration=config.migration.as_ref().ok_or("Separate migration binding is required")?;
            let migration=migration.control_config(migration.endpoint(base)?)?;
            openmis_coordination::control::initialize(&migration,control.expected_role()).await.map_err(|e|e.to_string())?;
        }
        let store=ControlStore::connect(control).await.map_err(|e|e.to_string())?;
        if action=="initialize" {
            store.register_installation(&config.installation,serde_json::json!({"release":"7.0.0","native_cycle_fixture":true,"database_versions":{"openbis_prod":"213","messages_prod":"001","pathinfo_prod":"010"}})).await.map_err(|e|e.to_string())?;
            return Ok(serde_json::json!({"state":"initialized_read_only","installation":config.installation,"compatibility_certified":false}));
        }
        let installation=store.installation().await.map_err(|e|e.to_string())?.ok_or("Fixture installation is not registered")?;
        if installation.id!=config.installation{return Err("Fixture installation identity differs".into());}
        if action=="mutate" {
            let settings=config.mutation.as_ref().ok_or("Mutation fixture settings required")?;
            return mutations::execute(store,&config.main,settings,base).await;
        }
        if action=="bind-storage" {
            let settings=config.storage.as_ref().ok_or("Storage settings required")?;
            files::bind(&store,&installation.id,installation.epoch,settings).await?;
            return Ok(serde_json::json!({"state":"fixture_storage_bound","compatibility_certified":false}));
        }
        let pool=config.main.pool(base).await?;
        let project_authorization=config.project_level_authorization.ok_or("Explicit native project authorization setting required")?;
        if action=="access" {
            let request=config.access.as_ref().ok_or("An explicit access probe is required")?;
            let output=reads::authorization(pool.clone(),store,&config.actor,project_authorization,request).await;
            pool.close().await;
            return output;
        }
        let mut output=reads::snapshot(pool.clone(),store.clone(),&config.actor,project_authorization).await?;
        output["adapter_revision"]=serde_json::json!(env!("OPENMIS_ADAPTER_REVISION"));
        if let Some(settings)=&config.storage {
            output["files"]=files::snapshot(pool.clone(),store,&config.actor,settings,base,project_authorization).await?;
        }
        pool.close().await;
        Ok::<Value,String>(output)
    })?;
    let bytes =
        serde_json::to_vec_pretty(&value).map_err(|_| "Cannot encode fixture observation")?;
    if bytes.len() > 16_777_216 {
        return Err("Fixture observation exceeds its byte budget".into());
    }
    let Some(path) = config.output else {
        println!(
            "{}",
            String::from_utf8(bytes).map_err(|_| "Cannot encode fixture result")?
        );
        return Ok(());
    };
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| "Cannot create fresh fixture evidence")?;
    output
        .write_all(&bytes)
        .and_then(|_| output.sync_all())
        .map_err(|_| "Cannot persist fixture evidence")?;
    println!("Native fixture observation persisted; no compatibility certification was produced.");
    Ok(())
}
