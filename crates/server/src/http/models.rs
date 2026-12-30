//! Approved-source metadata transport. Native writes are queued for the trusted
//! activation dispatcher; request bodies cannot carry a bundle or approval flag.
use super::{
    ServiceState, TraceId, auth, mutations,
    native::{self, Failure},
    operations, problem,
};
use crate::services::{model_preview::Error, model_reads::ModelView};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use openmis_contracts::dto;
use openmis_coordination::{jobs::Submission, operation::OperationRequest};
use std::sync::Arc;

pub(super) enum Read {
    Catalog,
    Release(String),
    Models,
    Model(String),
    Bundle(String),
    Applications,
}
fn encoded<T>(v: ModelView<T>) -> Result<Response, Failure> {
    native::encoded_json(v.json, &v.revision)
}

pub(super) async fn read(
    state: Arc<ServiceState>,
    query: Result<Read, Failure>,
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
    let raw_query = request.uri().query().map(str::to_owned);
    let result = async {
        let query = query?;
        let allowed: &[&str] = match query {
            Read::Catalog | Read::Models => &["limit", "cursor"],
            Read::Applications => &["limit", "cursor", "model_id"],
            _ => &[],
        };
        let params = native::query(raw_query.as_deref(), allowed)?;
        let actor = &auth.identity.identity.id;
        let service = state.model_reads.as_ref().ok_or(Failure::Unavailable)?;
        match query {
            Read::Catalog => encoded(service.catalog(actor, native::paging(&params)?).await?),
            Read::Models => encoded(service.models(actor, native::paging(&params)?).await?),
            Read::Applications => encoded(
                service
                    .applications(
                        actor,
                        params.get("model_id").map(String::as_str),
                        native::paging(&params)?,
                    )
                    .await?,
            ),
            Read::Release(id) => {
                native::id(&id)?;
                encoded(service.release(actor, &id).await?)
            }
            Read::Model(id) => {
                native::id(&id)?;
                encoded(service.model(actor, &id).await?)
            }
            Read::Bundle(id) => {
                native::id(&id)?;
                encoded(service.bundle(actor, &id).await?)
            }
        }
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
pub(super) async fn list(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    read(s, Ok(Read::Models), r).await
}
pub(super) async fn applications(State(s): State<Arc<ServiceState>>, r: Request) -> Response {
    read(s, Ok(Read::Applications), r).await
}
pub(super) async fn detail(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path(id)| Read::Model(id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}
pub(super) async fn bundle(
    State(s): State<Arc<ServiceState>>,
    p: Result<Path<String>, PathRejection>,
    r: Request,
) -> Response {
    read(
        s,
        p.map(|Path(id)| Read::Bundle(id))
            .map_err(|_| Failure::Invalid),
        r,
    )
    .await
}

pub(super) fn preview_error(e: Error, trace: &TraceId) -> Response {
    let (status, code, message, retryable) = match e {
        Error::Invalid => (
            StatusCode::BAD_REQUEST,
            "invalid_model_request",
            "The model request is invalid.",
            false,
        ),
        Error::NotFound => (
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
            false,
        ),
        Error::Precondition => (
            StatusCode::PRECONDITION_FAILED,
            "revision_mismatch",
            "The source or native model revision has changed.",
            false,
        ),
        Error::Conflict => (
            StatusCode::CONFLICT,
            "request_conflict",
            "The request conflicts with an existing operation.",
            false,
        ),
        Error::Expired => (
            StatusCode::GONE,
            "preview_expired",
            "Create a new preview before activation.",
            false,
        ),
        Error::SourceRejected => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "source_approval_required",
            "The selected source lacks current verified approval.",
            false,
        ),
        Error::Capacity => (
            StatusCode::SERVICE_UNAVAILABLE,
            "model_capacity",
            "Model processing capacity is exhausted.",
            true,
        ),
        Error::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "model_unavailable",
            "Model processing is temporarily unavailable.",
            true,
        ),
    };
    let mut response = problem(status, code, message, trace, retryable);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
pub(super) async fn get_preview(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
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
    let id = match path {
        Ok(Path(id)) => id,
        Err(_) => return Failure::Invalid.response(trace),
    };
    if let Err(e) =
        native::id(&id).and_then(|_| native::query(request.uri().query(), &[]).map(|_| ()))
    {
        return e.response(trace);
    };
    let Some(service) = &state.model_previews else {
        return Failure::Unavailable.response(trace);
    };
    match service.get(&auth.identity.identity.id, &id).await {
        Ok(value) => {
            native::encoded(&value, &value.revision.0).unwrap_or_else(|e| e.response(trace))
        }
        Err(e) => preview_error(e, trace),
    }
}
async fn request(
    state: &ServiceState,
    actor: String,
    target: Option<String>,
    request: Request,
) -> Result<OperationRequest, Failure> {
    match target {
        Some(id) => {
            super::durable::request::<dto::ApplyModelPreviewRequest>(
                state,
                actor,
                ("apply_model_preview", id),
                true,
                16 * 1024,
                request,
            )
            .await
        }
        None => {
            super::durable::request::<dto::PreviewModelRequest>(
                state,
                actor,
                ("preview_model", "model-previews".into()),
                false,
                16 * 1024,
                request,
            )
            .await
        }
    }
}

async fn submit(
    state: Arc<ServiceState>,
    target: Result<Option<String>, Failure>,
    incoming: Request,
) -> Response {
    let trace = incoming
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, incoming.headers(), true).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let target = match target {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let request = match request(&state, auth.identity.identity.id.clone(), target, incoming).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let Some(reads) = &state.model_reads else {
        return Failure::Unavailable.response(&trace);
    };
    if let Err(e) = reads.authorize(&auth.identity.identity.id, true).await {
        return Failure::from(e).response(&trace);
    };
    let id = if request.identity.operation_id == "preview_model" {
        let Some(service) = &state.model_previews else {
            return Failure::Unavailable.response(&trace);
        };
        match service.submit(request).await {
            Ok(v) => v.id,
            Err(e) => return preview_error(e, &trace),
        }
    } else {
        let Some(queue) = &state.model_queue else {
            return Failure::Closed.response(&trace);
        };
        // An identical retry is resolved by the durable queue before any native
        // inspection, including while its own publication barrier is held.
        match queue
            .submit_visible(request, vec!["native:definitions".into()])
            .await
        {
            Ok(Submission::Job(v)) => v.id,
            Ok(Submission::ExistingOperation(v)) => v.id,
            Err(e) => return mutations::job_error(e).response(&trace),
        }
    };
    operations::accepted(&state, &auth, &id, &trace)
        .await
        .unwrap_or_else(|e| e.response(&trace))
}
pub(super) async fn preview(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    submit(state, Ok(None), request).await
}
pub(super) async fn apply(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    submit(
        state,
        path.map(|Path(id)| Some(id)).map_err(|_| Failure::Invalid),
        request,
    )
    .await
}

pub(super) fn known(operation: &str) -> bool {
    matches!(operation, "preview_model" | "apply_model_preview")
}
pub(super) fn receipt_evidence(
    operation: &openmis_coordination::operation::OperationRecord,
) -> bool {
    operation.operation_id == "preview_model"
        || operation
            .receipt_authorization
            .as_ref()
            .is_none_or(|v| v == &serde_json::json!({"kind":"model_administration"}))
}
