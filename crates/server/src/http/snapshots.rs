use super::{
    ServiceState, TraceId, auth,
    entity_files::{failure, owner},
    native,
};
use axum::{
    extract::{Path, Request, State},
    response::Response,
};
use openmis_compatibility::openbis_7_0::storage::StorageError;
use std::sync::Arc;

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
    let query: Result<_, native::Failure> = (|| {
        let Path((kind, id)) = path.map_err(|_| native::Failure::Invalid)?;
        Ok((
            owner(&kind, &id)?,
            native::paging(&native::query(request.uri().query(), &["limit", "cursor"])?)?,
        ))
    })();
    let (owner, page) = match query {
        Ok(q) => q,
        Err(e) => return e.response(trace),
    };
    let Some(service) = &state.snapshots else {
        return failure(StorageError::Unavailable, trace);
    };
    match service
        .list(
            &auth.access.identity.id,
            auth.session.server_now,
            &owner,
            page,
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
    detail(state, path, request, false).await
}
pub(super) async fn entries(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    detail(state, path, request, true).await
}
async fn detail(
    state: Arc<ServiceState>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
    entries: bool,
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
    let allowed: &[&str] = if entries { &["limit", "cursor"] } else { &[] };
    let query = match native::query(request.uri().query(), allowed) {
        Ok(q) => q,
        Err(e) => return e.response(trace),
    };
    let Some(service) = &state.snapshots else {
        return failure(StorageError::Unavailable, trace);
    };
    let result = if entries {
        let page = match native::paging(&query) {
            Ok(q) => q,
            Err(e) => return e.response(trace),
        };
        service
            .entries(&auth.access.identity.id, auth.session.server_now, &id, page)
            .await
            .map(|page| native::encoded(&page.value, &page.revision))
    } else {
        service
            .get(&auth.access.identity.id, auth.session.server_now, &id)
            .await
            .map(|page| native::encoded(&page.value, &page.revision))
    };
    match result {
        Ok(response) => response.unwrap_or_else(|e| e.response(trace)),
        Err(e) => failure(e, trace),
    }
}
