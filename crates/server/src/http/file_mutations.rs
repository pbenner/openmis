//! Strict bounded transport and durable logical intent, without native writers.
use super::{
    ServiceState, TraceId, auth,
    mutations::{header, job_error},
    native::{self, Failure},
    operations,
};
use crate::services::file_commands::FileCommand;
use axum::{
    body::to_bytes,
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_coordination::{
    file_extensions::OwnerRef,
    jobs::Submission,
    operation::{OperationRequest, RequestIdentity},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy)]
enum Action {
    Directory,
    Update,
    Move,
    Copy,
    Trash,
    Restore,
    Purge,
    Snapshot,
    DeleteSnapshot,
}
impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Directory => "create_directory",
            Self::Update => "update_entity_file",
            Self::Move => "move_entity_file",
            Self::Copy => "copy_entity_file",
            Self::Trash => "trash_entity_file",
            Self::Restore => "restore_entity_file",
            Self::Purge => "purge_entity_file",
            Self::Snapshot => "create_snapshot",
            Self::DeleteSnapshot => "delete_snapshot",
        }
    }
    fn empty(self) -> bool {
        matches!(self, Self::Trash | Self::Purge | Self::DeleteSnapshot)
    }
}
fn decode<T: Wire>(text: &str) -> Result<Value, Failure> {
    serde_json::to_value(T::from_json(text).map_err(|_| Failure::Invalid)?)
        .map_err(|_| Failure::Invalid)
}
async fn submit(
    state: Arc<ServiceState>,
    action: Action,
    target: Result<String, Failure>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let authenticated = match auth::authenticate(&state, request.headers(), true).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        let target = target?;
        native::query(request.uri().query(), &[])?;
        let key = header(request.headers(), "idempotency-key")?
            .ok_or(Failure::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) || key.contains('\0') {
            return Err(Failure::Invalid);
        }
        let supplied = header(request.headers(), "if-match")?;
        let revision = if matches!(action, Action::Directory) {
            if supplied.is_some() {
                return Err(Failure::Invalid);
            }
            None
        } else {
            Some(
                StrongEtag::parse(supplied.ok_or(Failure::Required)?)
                    .map_err(|_| Failure::Invalid)?
                    .revision()
                    .to_owned(),
            )
        };
        if !action.empty()
            && !header(request.headers(), "content-type")?.is_some_and(|s| {
                s.split(';')
                    .next()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
            })
        {
            return Err(Failure::MediaType);
        }
        let bytes = to_bytes(request.into_body(), state.settings.max_request_bytes)
            .await
            .map_err(|_| Failure::Capacity)?;
        let slot = state
            .decoding
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::Capacity)?;
        let actor = authenticated.access.identity.id.clone();
        let (operation, command) = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let text = std::str::from_utf8(&bytes).map_err(|_| Failure::Invalid)?;
            let payload = match action {
                Action::Directory => decode::<dto::CreateDirectoryRequest>(text)?,
                Action::Update => decode::<dto::UpdateEntityFileRequest>(text)?,
                Action::Move | Action::Copy => decode::<dto::MoveCopyFileRequest>(text)?,
                Action::Restore => decode::<dto::RestoreFileRequest>(text)?,
                Action::Snapshot => decode::<dto::CreateSnapshotRequest>(text)?,
                _ => {
                    if !bytes.is_empty() {
                        return Err(Failure::Invalid);
                    }
                    json!({})
                }
            };
            let target = if matches!(action, Action::Directory) {
                OwnerRef {
                    kind: payload["owner"]["kind"]
                        .as_str()
                        .ok_or(Failure::Invalid)?
                        .into(),
                    id: payload["owner"]["id"]
                        .as_str()
                        .ok_or(Failure::Invalid)?
                        .into(),
                }
                .scope()
            } else {
                target
            };
            let operation = OperationRequest {
                principal: actor,
                idempotency_key: key,
                identity: RequestIdentity {
                    operation_id: action.name().into(),
                    preconditions: revision
                        .map(|r| BTreeMap::from([(target.clone(), r)]))
                        .unwrap_or_default(),
                    target,
                    payload,
                },
            };
            let command = FileCommand::parse(&operation).map_err(|_| Failure::Invalid)?;
            Ok::<_, Failure>((operation, command))
        })
        .await
        .map_err(|_| Failure::Unavailable)??;
        let queue = state.file_queue.as_ref().ok_or(Failure::Closed)?;
        let service = state.file_submissions.as_ref().ok_or(Failure::Closed)?;
        let identity = |submission| match submission {
            Submission::Job(job) => job.id,
            Submission::ExistingOperation(record) => record.id,
        };
        if let Some(existing) = queue.lookup_request(&operation).await.map_err(job_error)? {
            return Ok(identity(existing));
        }
        let targets = match service
            .targets(
                &operation.principal,
                authenticated.session.server_now,
                &command,
            )
            .await
        {
            Ok(targets) => targets,
            Err(error) => {
                if let Some(existing) = queue.lookup_request(&operation).await.map_err(job_error)? {
                    return Ok(identity(existing));
                }
                return Err(match error {
                    openmis_compatibility::openbis_7_0::storage::StorageError::NotFound => {
                        Failure::NotFound
                    }
                    openmis_compatibility::openbis_7_0::storage::StorageError::Capacity => {
                        Failure::Capacity
                    }
                    _ => Failure::Unavailable,
                });
            }
        };
        Ok(identity(
            queue
                .submit_visible(operation, targets)
                .await
                .map_err(job_error)?,
        ))
    }
    .await;
    match result {
        Ok(id) => operations::accepted(&state, &authenticated, &id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => e.response(&trace),
    }
}
pub(super) async fn directory(
    State(state): State<Arc<ServiceState>>,
    request: Request,
) -> Response {
    submit(state, Action::Directory, Ok(String::new()), request).await
}
pub(super) async fn snapshot(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> Response {
    let target = path
        .map_err(|_| Failure::Invalid)
        .and_then(|Path((kind, id))| {
            super::entity_files::owner(&kind, &id)?;
            Ok(OwnerRef { kind, id }.scope())
        });
    submit(state, Action::Snapshot, target, request).await
}
macro_rules! file_route {
    ($name:ident, $action:ident, $prefix:literal) => {
        pub(super) async fn $name(
            State(state): State<Arc<ServiceState>>,
            path: Result<Path<String>, PathRejection>,
            request: Request,
        ) -> Response {
            let target = path.map_err(|_| Failure::Invalid).and_then(|Path(id)| {
                native::id(&id)?;
                Ok(format!("{}{}", $prefix, id))
            });
            submit(state, Action::$action, target, request).await
        }
    };
}
file_route!(update, Update, "entity-file:");
file_route!(move_file, Move, "entity-file:");
file_route!(copy, Copy, "entity-file:");
file_route!(trash, Trash, "entity-file:");
file_route!(restore, Restore, "entity-file:");
file_route!(purge, Purge, "entity-file:");
file_route!(delete_snapshot, DeleteSnapshot, "snapshot:");
