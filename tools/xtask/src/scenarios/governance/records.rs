//! Explicit native record assembly for the guided-form acceptance fixture.
use super::{services::Context, settings::Connection};
use openmis_compatibility::openbis_7_0::{
    mutations::NativeMutationRules,
    storage::{AuxiliaryIdentity, AuxiliaryKind},
};
use openmis_server::services::{
    native::{MessagesSettings, NativeServices, NativeSettings},
    process_guidance::ProcessGuidance,
};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub main_resource: String,
    pub messages: Connection,
    pub messages_resource: String,
    pub messages_system_identifier: String,
    pub default_datastore: String,
    pub continuous_sample_codes: Option<bool>,
    pub datasets_without_collection: Option<String>,
}
impl Context {
    pub async fn record_services(
        &self,
        settings: &Settings,
        base: &Path,
    ) -> Result<NativeServices, String> {
        let guidance = ProcessGuidance::new(self.store.clone(), self.repositories.clone())
            .map_err(|_| "Invalid process guidance policy")?;
        NativeServices::new(
            self.native.clone(),
            self.access.clone(),
            self.publication.clone(),
            NativeSettings {
                main_resource: settings.main_resource.clone(),
                messages: Some(MessagesSettings {
                    resource: settings.messages_resource.clone(),
                    identity: AuxiliaryIdentity {
                        kind: AuxiliaryKind::Messages,
                        database: settings.messages.database.clone(),
                        system_identifier: settings.messages_system_identifier.clone(),
                    },
                    pool: settings.messages.pool(base, true).await?,
                }),
                default_datastore: Some(settings.default_datastore.clone()),
                rules: NativeMutationRules::from_native_settings(
                    settings.continuous_sample_codes,
                    settings.datasets_without_collection.as_deref(),
                ),
                reads: self.read_settings(),
            },
        )
        .map(|service| service.with_process_guidance(guidance))
        .map_err(|_| "Invalid native record settings".into())
    }
}
