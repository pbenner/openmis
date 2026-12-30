//! Explicit participant assembly shared by file edits and upload finalization.
use super::{AfsCatalog, AfsReadServices, AfsStager};
use crate::services::native::NativeServices;
use openmis_coordination::{
    control::ControlStore, coordinator::CoordinatorError, storage_participant::StorageParticipant,
};
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct PathinfoSettings {
    pub resource: String,
    pub identity: openmis_compatibility::openbis_7_0::storage::AuxiliaryIdentity,
    pub pool: sqlx::PgPool,
}
#[derive(Clone)]
pub struct AfsWorkerDependencies {
    pub control: ControlStore,
    pub native: NativeServices,
    pub catalog: Arc<AfsCatalog>,
    pub reads: Arc<AfsReadServices>,
    pub stager: Arc<AfsStager>,
    pub storage: StorageParticipant,
}
#[derive(Clone)]
pub struct AfsWorkerSettings {
    pub pathinfo: PathinfoSettings,
    pub max_concurrent_staging: usize,
    pub staging_deadline: Duration,
}

pub(crate) async fn validate_dependencies(
    deps: &AfsWorkerDependencies,
    settings: &AfsWorkerSettings,
) -> Result<(), CoordinatorError> {
    let catalog = deps.catalog.settings();
    let messages = deps
        .native
        .settings
        .messages
        .as_ref()
        .ok_or(CoordinatorError::Invalid)?;
    if catalog.main_resource != deps.native.settings.main_resource
        || catalog.messages.resource != messages.resource
        || catalog.messages.identity != messages.identity
        || catalog.pathinfo.resource != settings.pathinfo.resource
        || catalog.pathinfo.identity != settings.pathinfo.identity
        || deps
            .catalog
            .databases()
            .iter()
            .any(|r| r == deps.storage.resource())
        || !(1..=16).contains(&settings.max_concurrent_staging)
        || settings.staging_deadline.is_zero()
        || settings.staging_deadline > Duration::from_secs(86400)
    {
        return Err(CoordinatorError::Invalid);
    }
    let installation = deps
        .control
        .installation()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
        .ok_or(CoordinatorError::Unavailable)?;
    if installation.id != deps.storage.installation() || installation.epoch != deps.storage.epoch()
    {
        return Err(CoordinatorError::StaleOwner);
    }
    Ok(())
}
