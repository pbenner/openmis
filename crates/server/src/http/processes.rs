//! Workflow composition routes; source definitions remain immutable catalog data.
use super::{
    ServiceState, TraceId, auth, durable,
    native::{self, Failure},
    operations, problem,
};
use crate::services::processes::Error;
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use openmis_contracts::dto;
use std::sync::Arc;

pub(super) fn known(operation: &str) -> bool {
    matches!(
        operation,
        "create_process" | "update_process" | "publish_process"
    )
}
fn failure(e: Error, trace: &TraceId) -> Response {
    let (status, code, message, retryable) = match e {
        Error::Invalid => (
            StatusCode::BAD_REQUEST,
            "invalid_process_request",
            "The workflow or its metadata bindings are invalid.",
            false,
        ),
        Error::NotFound | Error::Forbidden => (
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
            false,
        ),
        Error::Precondition => (
            StatusCode::PRECONDITION_FAILED,
            "revision_mismatch",
            "The process revision has changed.",
            false,
        ),
        Error::Conflict => (
            StatusCode::CONFLICT,
            "request_conflict",
            "The request conflicts with an existing operation or process state.",
            false,
        ),
        Error::PendingProposal => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "pending_metadata_proposals",
            "Publication requires approved metadata definitions without pending proposals.",
            false,
        ),
        Error::StaleCursor => (
            StatusCode::CONFLICT,
            "stale_cursor",
            "The process view changed. Restart pagination.",
            false,
        ),
        Error::Capacity => (
            StatusCode::SERVICE_UNAVAILABLE,
            "process_capacity",
            "Process capacity is exhausted.",
            true,
        ),
        Error::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "process_unavailable",
            "Process services are temporarily unavailable.",
            true,
        ),
    };
    let mut response = problem(status, code, message, trace, retryable);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
async fn read(
    state: Arc<ServiceState>,
    selection: Result<Option<(String, Option<String>)>, Failure>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(v) => v,
        Err(e) => return e.response(trace),
    };
    let selected = match selection {
        Ok(v) => v,
        Err(e) => return e.response(trace),
    };
    let allowed: &[&str] = if selected.is_none() {
        &["limit", "cursor"]
    } else {
        &[]
    };
    let params = match native::query(request.uri().query(), allowed) {
        Ok(v) => v,
        Err(e) => return e.response(trace),
    };
    let Some(service) = &state.processes else {
        return Failure::Unavailable.response(trace);
    };
    let actor = &auth.identity.identity.id;
    let now = auth.session.server_now;
    if let Some((id, revision)) = selected {
        if let Err(e) = native::id(&id).and_then(|_| revision.as_deref().map_or(Ok(()), native::id))
        {
            return e.response(trace);
        }
        match service.get(actor, &id, revision.as_deref(), now).await {
            Ok(value) => {
                native::encoded(&value, &value.revision.0).unwrap_or_else(|e| e.response(trace))
            }
            Err(e) => failure(e, trace),
        }
    } else {
        let page = match native::paging(&params) {
            Ok(v) => v,
            Err(e) => return e.response(trace),
        };
        match service.list(actor, page, now).await {
            Ok(page) => {
                native::encoded(&page.value, &page.revision).unwrap_or_else(|e| e.response(trace))
            }
            Err(e) => failure(e, trace),
        }
    }
}
pub(super) async fn list(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    read(s, Ok(None), r).await
}
pub(super) async fn get(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path(id)| Some((id, None)))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
pub(super) async fn revision(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<(String, String)>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path((id, rev))| Some((id, Some(rev))))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
async fn submit(
    state: Arc<ServiceState>,
    route: Result<(&str, String), Failure>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), true).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let route = match route {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let conditional = route.0 != "create_process";
    let input = if route.0 == "publish_process" {
        durable::request::<dto::PublishProcessRequest>(
            &state,
            auth.identity.identity.id.clone(),
            route,
            conditional,
            16 * 1024,
            request,
        )
        .await
    } else {
        durable::request::<dto::ProcessDraftRequest>(
            &state,
            auth.identity.identity.id.clone(),
            route,
            conditional,
            4 * 1024 * 1024,
            request,
        )
        .await
    };
    let input = match input {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let Some(service) = &state.processes else {
        return Failure::Unavailable.response(&trace);
    };
    match service.submit(input, auth.session.server_now).await {
        Ok(record) => operations::accepted(&state, &auth, &record.id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => failure(e, &trace),
    }
}
pub(super) async fn create(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    submit(s, Ok(("create_process", "processes".into())), r).await
}
pub(super) async fn update(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    submit(
        s,
        p.map(|Path(id)| ("update_process", id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
pub(super) async fn publish(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    submit(
        s,
        p.map(|Path(id)| ("publish_process", id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
