//! Trusted mutable-file workers. HTTP replicas enqueue logical commands; only
//! this service holds native write and explicitly configured storage capabilities.
mod dispatch;
mod mutation;
mod native;
mod native_result;
pub use dispatch::FileMutationDispatcher;
mod preparation;
mod verification;
use super::{
    file_commands::FileCommand,
    files::{AfsCatalogPlan, AfsCatalogVerification, ResolvedFile, StagedAfsCommand},
    files::{AfsWorkerDependencies, AfsWorkerSettings},
};
use openmis_coordination::{
    coordinator::CoordinatorError,
    file_extensions::{AnnotationContent, FileSnapshot, OwnerRef, SnapshotManifest},
    file_identities::FileBinding,
    operation::OperationRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

pub type NativeFileTime =
    Arc<dyn Fn(i64) -> Result<String, openmis_domain::files::Error> + Send + Sync>;
#[derive(Clone)]
pub struct FileMutationServices {
    deps: Arc<AfsWorkerDependencies>,
    settings: Arc<AfsWorkerSettings>,
    staging: Arc<tokio::sync::Semaphore>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    local_time: NativeFileTime,
}
pub struct FileMutation {
    services: FileMutationServices,
    request: OperationRequest,
    staged: Option<StagedAfsCommand>,
    selections: Vec<ResolvedFile>,
    effect: Effect,
    plan: Option<AfsCatalogPlan>,
    authorization: Option<Value>,
}
enum Effect {
    Annotation {
        content: AnnotationContent,
    },
    Snapshot(SnapshotManifest),
    DeleteSnapshot(FileSnapshot),
    Directory {
        id: String,
        owner: OwnerRef,
        path: String,
        parent: Option<FileBinding>,
    },
    Native(NativeEffect),
}
struct NewBinding {
    id: String,
    owner: OwnerRef,
    path: String,
}
struct NativeEffect {
    before: Vec<FileBinding>,
    created: Vec<NewBinding>,
    result_id: String,
    parent: Option<FileBinding>,
    purge: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectCheck {
    path: String,
    before: Option<String>,
    after: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationInput {
    catalog: AfsCatalogVerification,
    objects: Vec<ObjectCheck>,
    bindings: Vec<openmis_coordination::file_identities::BindingChange>,
    snapshot: Option<SnapshotCheck>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotCheck {
    manifest: SnapshotManifest,
    root: String,
}
fn control_error(error: openmis_coordination::management::ManagementError) -> CoordinatorError {
    use openmis_coordination::management::ManagementError as E;
    match error {
        E::Unavailable => CoordinatorError::Unavailable,
        E::Capacity => CoordinatorError::Busy,
        E::NotFound => CoordinatorError::Business("not_found".into()),
        _ => CoordinatorError::Precondition,
    }
}
fn read_error(
    error: openmis_compatibility::openbis_7_0::storage::StorageError,
) -> CoordinatorError {
    use openmis_compatibility::openbis_7_0::storage::StorageError as E;
    match error {
        E::NotFound => CoordinatorError::Business("not_found".into()),
        E::Capacity => CoordinatorError::Busy,
        _ => CoordinatorError::Unavailable,
    }
}
