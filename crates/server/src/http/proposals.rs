//! Inactive source proposals, immutable audit reads and verified review checks.
use super::{
    ServiceState, TraceId, auth, durable,
    native::{self, Failure},
    operations, problem,
};
use crate::services::proposals::Error;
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
        "create_schema_proposal" | "update_schema_proposal" | "check_schema_proposal_review"
    )
}
fn failure(e: Error, trace: &TraceId) -> Response {
    let (status, code, message, retryable) = match e {
        Error::Invalid => (
            StatusCode::BAD_REQUEST,
            "invalid_proposal_request",
            "The proposal or review reference is invalid.",
            false,
        ),
        Error::Forbidden | Error::NotFound => (
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
            false,
        ),
        Error::Precondition => (
            StatusCode::PRECONDITION_FAILED,
            "revision_mismatch",
            "The proposal or candidate revision has changed.",
            false,
        ),
        Error::Conflict => (
            StatusCode::CONFLICT,
            "request_conflict",
            "The request conflicts with an existing operation.",
            false,
        ),
        Error::StaleCursor => (
            StatusCode::CONFLICT,
            "stale_cursor",
            "The proposal view changed. Restart pagination.",
            false,
        ),
        Error::Capacity => (
            StatusCode::SERVICE_UNAVAILABLE,
            "proposal_capacity",
            "Proposal capacity is exhausted.",
            true,
        ),
        Error::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "proposal_unavailable",
            "Proposal services are temporarily unavailable.",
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
    id: Result<Option<String>, Failure>,
    package: bool,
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
    let id = match id {
        Ok(v) => v,
        Err(e) => return e.response(trace),
    };
    let allowed: &[&str] = if package {
        &[]
    } else if id.is_some() {
        &["revision"]
    } else {
        &["limit", "cursor"]
    };
    let params = match native::query(request.uri().query(), allowed) {
        Ok(v) => v,
        Err(e) => return e.response(trace),
    };
    let Some(service) = &state.proposals else {
        return Failure::Unavailable.response(trace);
    };
    let actor = &auth.identity.identity.id;
    let now = auth.session.server_now;
    let result = if let Some(id) = id {
        if let Err(e) = native::id(&id) {
            return e.response(trace);
        }
        if package {
            service.export(actor, &id, now).await
        } else {
            let revision = params.get("revision").map(String::as_str);
            if let Some(rev) = revision
                && let Err(e) = native::id(rev)
            {
                return e.response(trace);
            }
            service.get(actor, &id, revision, now).await
        }
    } else {
        let page = match native::paging(&params) {
            Ok(v) => v,
            Err(e) => return e.response(trace),
        };
        service.list(actor, page, now).await
    };
    match result {
        Ok(view) => match native::encoded_json(view.json, &view.revision) {
            Ok(mut response) => {
                if package {
                    response.headers_mut().insert(
                        header::CONTENT_DISPOSITION,
                        HeaderValue::from_static(
                            "attachment; filename=\"openmis-schema-review-package.json\"",
                        ),
                    );
                }
                response
            }
            Err(e) => e.response(trace),
        },
        Err(e) => failure(e, trace),
    }
}
pub(super) async fn list(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    read(s, Ok(None), false, r).await
}
pub(super) async fn get(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path(id)| Some(id)).map_err(|_| Failure::Invalid),
        false,
        r,
    )
    .await
}
pub(super) async fn package(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path(id)| Some(id)).map_err(|_| Failure::Invalid),
        true,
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
    let conditional = route.0 != "create_schema_proposal";
    let input = if route.0 == "check_schema_proposal_review" {
        durable::request::<dto::CheckSchemaReviewRequest>(
            &state,
            auth.identity.identity.id.clone(),
            route,
            conditional,
            512 * 1024,
            request,
        )
        .await
    } else {
        durable::request::<dto::SchemaProposalDraftRequest>(
            &state,
            auth.identity.identity.id.clone(),
            route,
            conditional,
            72 * 1024 * 1024,
            request,
        )
        .await
    };
    let input = match input {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let Some(service) = &state.proposals else {
        return Failure::Unavailable.response(&trace);
    };
    match service.submit(input, auth.session.server_now).await {
        Ok(receipt) => operations::accepted(&state, &auth, &receipt.id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => failure(e, &trace),
    }
}
pub(super) async fn create(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    submit(
        s,
        Ok(("create_schema_proposal", "schema-proposals".into())),
        r,
    )
    .await
}
pub(super) async fn update(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    submit(
        s,
        p.map(|Path(id)| ("update_schema_proposal", id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
pub(super) async fn check(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    submit(
        s,
        p.map(|Path(id)| ("check_schema_proposal_review", id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
