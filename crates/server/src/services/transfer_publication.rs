//! Trusted upload finalization. All copying finishes before native transaction
//! admission; main, messages, pathinfo and the complete tree share one decision.
mod afs;
mod dispatch;
mod mutation;
mod preparation;
mod verification;
mod verified;
use super::{
    chunks::VerifiedUpload,
    native::{NativeServices, failure, read_failure},
};
pub use afs::{
    AfsTransferDependencies, AfsTransferMutation, AfsTransferServices, AfsTransferSettings,
};
pub use dispatch::TransferDispatcher;
use openmis_compatibility::openbis_7_0::{
    mutations::{PhysicalRegistration, PlannedCreation},
    storage::{DatasetCreatedNotification, PathinfoEntry, PathinfoRegistration, StoreBindings},
};
use openmis_coordination::{
    control::ControlStore,
    coordinator::CoordinatorError,
    operation::OperationRequest,
    storage_participant::{StagedTree, StorageParticipant},
    transfers::Transfer,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::Arc, time::Duration};

pub use crate::services::files::PathinfoSettings;
#[derive(Clone)]
pub struct DatasetTransferSettings {
    pub pathinfo: PathinfoSettings,
    pub bindings: StoreBindings,
    pub datastore: String,
    pub store_uuid: String,
    pub share: String,
    pub max_tree_entries: usize,
    pub max_tree_bytes: usize,
    pub max_concurrent_staging: usize,
    pub staging_deadline: Duration,
}
#[derive(Clone)]
pub struct DatasetTransferServices {
    control: ControlStore,
    native: NativeServices,
    settings: DatasetTransferSettings,
    storage: StorageParticipant,
    staging: Arc<tokio::sync::Semaphore>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}
/// Opaque admitted work; creation requires verified private bytes and a matching
/// sealed transfer. Deployment gives this capability only to the active worker.
pub struct DatasetTransferMutation {
    services: DatasetTransferServices,
    request: OperationRequest,
    transfer: Transfer,
    tree: Option<StagedTree>,
    creation: Option<PlannedCreation>,
    pathinfo: Option<PathinfoRegistration>,
    notification: Option<DatasetCreatedNotification>,
    guidance: Option<super::process_guidance::Observation>,
    authorization: Option<Value>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationInput {
    entity: Value,
    datastore: String,
    physical: PhysicalRegistration,
    location: String,
    pathinfo_id: i64,
    files: Vec<(i64, Option<i64>, PathinfoEntry)>,
    notification_id: i64,
    notification_process: String,
}
const FORMAT: &str = "openmis.physical-transfer/1";
fn transfer_error(e: openmis_coordination::transfers::Error) -> CoordinatorError {
    use openmis_coordination::transfers::Error;
    match e {
        Error::Invalid => CoordinatorError::Invalid,
        Error::NotFound => CoordinatorError::Business("not_found".into()),
        Error::Conflict | Error::StaleCursor => CoordinatorError::Conflict,
        Error::Precondition | Error::Expired => CoordinatorError::Precondition,
        Error::Capacity => CoordinatorError::Busy,
        Error::StaleOwner => CoordinatorError::StaleOwner,
        Error::Unavailable => CoordinatorError::Unavailable,
    }
}
