//! Fresh native observations are collected by the isolated fixture operator over
//! a private socket. API callers can only select the registered profile ID.
use super::{services::Context, settings::Connection};
use openmis_compatibility::assessment::{
    InstallationObservation, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use openmis_server::{
    http::ServiceState,
    services::compatibility::{
        CompatibilityServices, Error,
        assessment::{AssessmentSource, LocalObservations},
    },
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub profile: PathBuf,
    pub collector_socket: PathBuf,
    pub databases: BTreeMap<String, Database>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Database {
    pub connection: Connection,
    pub system_identifier: String,
}
struct Collector {
    socket: PathBuf,
}
impl LocalObservations for Collector {
    fn collect(
        &self,
        include_storage: bool,
    ) -> Pin<Box<dyn Future<Output = Result<InstallationObservation, Error>> + Send + '_>> {
        Box::pin(async move {
            let mut socket = tokio::net::UnixStream::connect(&self.socket)
                .await
                .map_err(|_| Error::Unavailable)?;
            let input = format!("{{\"include_storage\":{include_storage}}}\n");
            socket
                .write_all(input.as_bytes())
                .await
                .map_err(|_| Error::Unavailable)?;
            socket.shutdown().await.map_err(|_| Error::Unavailable)?;
            let mut bytes = Vec::new();
            socket
                .take(16_777_217)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| Error::Unavailable)?;
            if bytes.len() > 16_777_216 {
                return Err(Error::Unavailable);
            }
            let mut value =
                InstallationObservation::from_json(&bytes).map_err(|_| Error::Unavailable)?;
            value.adapter_revision = env!("OPENMIS_ADAPTER_REVISION").into();
            Ok(value)
        })
    }
}
pub(super) async fn attach(
    settings: &Settings,
    base: &Path,
    context: &Context,
    state: &mut Arc<ServiceState>,
) -> Result<(), String> {
    let profile = crate::fencing::path(base, &settings.profile)?;
    let text = crate::fencing::private_text(&profile, 16_777_216)?;
    let profile = Profile::from_json(text.as_bytes()).map_err(|_| "Invalid assessment profile")?;
    let socket = crate::fencing::path(base, &settings.collector_socket)?;
    let mut databases = BTreeMap::new();
    for (name, database) in &settings.databases {
        let pool = database.connection.pool(base, true).await?;
        let reader = CatalogReader::new(
            pool,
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
        .map_err(|_| "Invalid native assessment reader")?;
        databases.insert(name.clone(), reader);
    }
    let source = AssessmentSource::new(profile, databases, Arc::new(Collector { socket }))
        .map_err(|_| "Invalid native assessment source")?;
    let service = CompatibilityServices::new(
        context.store.clone(),
        context.access.clone(),
        vec![source],
        Duration::from_secs(60),
        1_048_576,
    )
    .map_err(|_| "Invalid management services")?;
    ServiceState::attach_compatibility(state, service)?;
    Ok(())
}
