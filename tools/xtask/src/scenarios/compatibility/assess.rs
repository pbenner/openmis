//! Use the production catalog collector and qualification policy for fixture evidence.
use super::Connection;
use openmis_compatibility::assessment::{
    Assessment, InstallationObservation, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    profile: PathBuf,
    observation: PathBuf,
    databases: BTreeMap<String, Database>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Database {
    connection: Connection,
    system_identifier: String,
}
fn input(base: &Path, path: &Path) -> Result<Vec<u8>, String> {
    let path = crate::fencing::path(base, path)?;
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| "Assessment input unavailable")?;
    if !metadata.is_file() || metadata.len() > 16_777_216 {
        return Err("Assessment input must be a bounded regular file".into());
    }
    std::fs::read(path).map_err(|_| "Cannot read assessment input".into())
}
pub(super) async fn evaluate(settings: &Settings, base: &Path) -> Result<Value, String> {
    let profile =
        Profile::from_json(&input(base, &settings.profile)?).map_err(|_| "Invalid profile")?;
    let mut observed = InstallationObservation::from_json(&input(base, &settings.observation)?)
        .map_err(|_| "Invalid observation")?;
    observed.databases.clear();
    for (name, database) in &settings.databases {
        let pool = database.connection.pool(base).await?;
        let reader = CatalogReader::new(
            pool.clone(),
            DatabaseBinding {
                database: database.connection.database.clone(),
                system_identifier: database.system_identifier.clone(),
            },
            CatalogLimits {
                max_rows: 65536,
                max_bytes: 16_777_216,
                deadline: Duration::from_secs(30),
            },
        )
        .map_err(|e| e.to_string())?;
        observed.databases.insert(
            name.clone(),
            reader.inspect().await.map_err(|e| e.to_string())?,
        );
        pool.close().await;
    }
    observed.adapter_revision = env!("OPENMIS_ADAPTER_REVISION").into();
    let assessment = Assessment::evaluate(&profile, &observed).map_err(|e| e.to_string())?;
    Ok(json!({"assessment": assessment, "observation": observed}))
}
