use super::{ServiceState, TraceId, auth, native};
mod downloads;
use crate::services::entity_files::FileBrowse;
use axum::{
    extract::{Path, Request, State},
    response::Response,
};
pub(super) use downloads::download;
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_domain::{entities::mutations::RecordClass, files::Owner};
use std::sync::Arc;

pub(super) fn failure(error: StorageError, trace: &TraceId) -> Response {
    match error {
        StorageError::InvalidPath | StorageError::InvalidConfiguration => native::Failure::Invalid,
        StorageError::NotFound => native::Failure::NotFound,
        StorageError::Capacity => native::Failure::Capacity,
        StorageError::StaleCursor => native::Failure::StaleCursor,
        StorageError::Unsupported => native::Failure::Unsupported,
        _ => native::Failure::Unavailable,
    }
    .response(trace)
}
pub(super) fn owner(kind: &str, id: &str) -> Result<Owner, native::Failure> {
    native::id(id)?;
    Ok(Owner {
        kind: match kind {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(native::Failure::NotFound),
        },
        id: id.into(),
    })
}
pub(super) async fn list(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(e) => return e.response(trace),
    };
    let query = (|| {
        let Path((kind, id)) = path.map_err(|_| native::Failure::Invalid)?;
        let owner = owner(&kind, &id)?;
        let query = native::query(
            request.uri().query(),
            &["limit", "cursor", "parent_id", "state"],
        )?;
        let page = native::paging(&query)?;
        let parent_id = query.get("parent_id").cloned();
        if let Some(id) = &parent_id {
            native::id(id)?;
        }
        let trashed = match query.get("state").map(String::as_str) {
            None | Some("active") => false,
            Some("trashed") => true,
            _ => return Err(native::Failure::Invalid),
        };
        Ok((
            owner,
            FileBrowse {
                parent_id,
                trashed,
                page,
            },
        ))
    })();
    let (owner, browse) = match query {
        Ok(q) => q,
        Err(e) => return e.response(trace),
    };
    let Some(service) = &state.entity_files else {
        return failure(StorageError::Unavailable, trace);
    };
    match service
        .list(
            &auth.access.identity.id,
            auth.session.server_now,
            &owner,
            browse,
        )
        .await
    {
        Ok(page) => {
            native::encoded(&page.value, &page.revision).unwrap_or_else(|e| e.response(trace))
        }
        Err(e) => failure(e, trace),
    }
}
pub(super) async fn get(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(e) => return e.response(trace),
    };
    let id = match path {
        Ok(Path(id)) if native::id(&id).is_ok() => id,
        _ => return native::Failure::Invalid.response(trace),
    };
    if let Err(e) = native::query(request.uri().query(), &[]) {
        return e.response(trace);
    }
    let Some(service) = &state.entity_files else {
        return failure(StorageError::Unavailable, trace);
    };
    match service
        .get(&auth.access.identity.id, auth.session.server_now, &id)
        .await
    {
        Ok(page) => {
            native::encoded(&page.value, &page.revision).unwrap_or_else(|e| e.response(trace))
        }
        Err(e) => failure(e, trace),
    }
}
