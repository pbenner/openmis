mod mutation;
mod preparation;
mod verification;
use super::*;
use crate::services::files::{
    AfsCatalogPlan, AfsCatalogVerification, ResolvedFile, StagedAfsCommand,
};
use openmis_coordination::{
    file_identities::{BindingChange, FileBinding},
    transfers::PublishedResource,
};
use std::collections::BTreeMap;

pub use crate::services::files::{
    AfsWorkerDependencies as AfsTransferDependencies, AfsWorkerSettings as AfsTransferSettings,
};
#[derive(Clone)]
pub struct AfsTransferServices {
    deps: Arc<AfsTransferDependencies>,
    settings: Arc<AfsTransferSettings>,
    staging: Arc<tokio::sync::Semaphore>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}
impl AfsTransferServices {
    pub(super) fn resource(&self) -> &str {
        self.deps.storage.resource()
    }
}
pub struct AfsTransferMutation {
    services: AfsTransferServices,
    request: OperationRequest,
    transfer: Transfer,
    staged: Option<StagedAfsCommand>,
    selection: Option<ResolvedFile>,
    changes: Vec<BindingChange>,
    paths: Vec<PublicationPath>,
    resources: Vec<PublishedResource>,
    plan: Option<AfsCatalogPlan>,
    authorization: Option<Value>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicationPath {
    path: String,
    file_id: String,
    before: Option<String>,
    after: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationInput {
    catalog: AfsCatalogVerification,
    paths: Vec<PublicationPath>,
}
const FORMAT: &str = openmis_coordination::transfers::AFS_PUBLICATION_FORMAT;
fn control_error(error: openmis_coordination::management::ManagementError) -> CoordinatorError {
    use openmis_coordination::management::ManagementError;
    match error {
        ManagementError::Unavailable => CoordinatorError::Unavailable,
        ManagementError::Capacity => CoordinatorError::Busy,
        ManagementError::NotFound => CoordinatorError::Business("not_found".into()),
        _ => CoordinatorError::Precondition,
    }
}
fn read_error(
    error: openmis_compatibility::openbis_7_0::storage::StorageError,
) -> CoordinatorError {
    use openmis_compatibility::openbis_7_0::storage::StorageError;
    match error {
        StorageError::NotFound => CoordinatorError::Business("not_found".into()),
        StorageError::Capacity => CoordinatorError::Busy,
        _ => CoordinatorError::Unavailable,
    }
}
