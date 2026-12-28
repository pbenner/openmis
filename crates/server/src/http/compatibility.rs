//! Public management is data-only. Physical actions require the local controller.
use super::{ServiceState, TraceId, auth, native, operations, problem};
use crate::services::compatibility::{CompatibilityServices, Error};
use axum::{
    body::to_bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_coordination::operation::{OperationRequest, RequestIdentity};
use openmis_domain::authorization::instance_administrator;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

fn failure(error: Error, trace: &TraceId) -> Response {
    let (status, code, detail) = match error {
        Error::Forbidden => (
            StatusCode::FORBIDDEN,
            "administrator_required",
            "Native instance administrator permission is required.",
        ),
        Error::Invalid => (
            StatusCode::BAD_REQUEST,
            "invalid_management_request",
            "The management request is invalid.",
        ),
        Error::MediaType => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "A JSON request body is required.",
        ),
        Error::NotFound => (
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
        ),
        Error::Unsupported => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "assessment_profile_unavailable",
            "The requested assessment profile has no registered local collector.",
        ),
        Error::Conflict => (
            StatusCode::CONFLICT,
            "management_conflict",
            "The request conflicts with the recorded identity or installation state; initial legacy enrollment requires the local operator.",
        ),
        Error::Precondition => (
            StatusCode::PRECONDITION_FAILED,
            "revision_mismatch",
            "The handover revision has changed.",
        ),
        Error::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "management_unavailable",
            "Management state or current authorization is temporarily unavailable.",
        ),
        Error::Capacity => (
            StatusCode::SERVICE_UNAVAILABLE,
            "management_capacity",
            "The management request exceeds available capacity.",
        ),
    };
    let mut response = problem(
        status,
        code,
        detail,
        trace,
        status == StatusCode::SERVICE_UNAVAILABLE,
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}
fn service(state: &ServiceState) -> Result<&CompatibilityServices, Error> {
    state.compatibility.as_deref().ok_or(Error::Unavailable)
}
async fn authorize(
    state: &ServiceState,
    headers: &HeaderMap,
    mutation: bool,
    trace: &TraceId,
) -> Result<crate::auth::sessions::Authenticated, Response> {
    let auth = auth::authenticate(state, headers, mutation)
        .await
        .map_err(|e| e.response(trace))?;
    if !instance_administrator(&auth.access, auth.session.server_now) {
        return Err(failure(Error::Forbidden, trace));
    }
    service(state)
        .map_err(|e| failure(e, trace))?
        .authorize(&auth.access, auth.session.server_now)
        .await
        .map_err(|e| failure(e, trace))?;
    Ok(auth)
}
fn response<T: Wire>(value: &T, revision: &str) -> Result<Response, Error> {
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        value.to_json().map_err(|_| Error::Unavailable)?,
    )
        .into_response();
    response.headers_mut().insert(
        header::ETAG,
        format!("\"{revision}\"")
            .parse()
            .map_err(|_| Error::Unavailable)?,
    );
    Ok(response)
}
pub(super) async fn report(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    if let Err(e) = authorize(&state, request.headers(), false, &trace).await {
        return e;
    }
    if native::query(request.uri().query(), &[]).is_err() {
        return failure(Error::Invalid, &trace);
    }
    let result = async {
        let value = service(&state)?.report().await?;
        response(&value, &value.revision.0)
    }
    .await;
    result.unwrap_or_else(|e| failure(e, &trace))
}
pub(super) async fn handover(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    if let Err(e) = authorize(&state, request.headers(), false, &trace).await {
        return e;
    }
    if native::query(request.uri().query(), &[]).is_err() {
        return failure(Error::Invalid, &trace);
    }
    let id = match path {
        Ok(Path(id)) if native::id(&id).is_ok() => id,
        _ => return failure(Error::Invalid, &trace),
    };
    let result = async {
        let value = service(&state)?.handover(&id).await?;
        response(&value, &value.revision.0)
    }
    .await;
    result.unwrap_or_else(|e| failure(e, &trace))
}
pub(super) async fn assess(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    submit(
        state,
        "create_compatibility_assessment",
        Ok("compatibility".into()),
        request,
    )
    .await
}
pub(super) async fn create(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    submit(state, "create_handover", Ok("handovers".into()), request).await
}
pub(super) async fn update(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let target = path.map_err(|_| Error::Invalid).and_then(|Path(id)| {
        native::id(&id).map_err(|_| Error::Invalid)?;
        Ok(format!("handover:{id}"))
    });
    submit(state, "update_handover", target, request).await
}
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Error> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str().map_err(|_| Error::Invalid))
        .transpose()?;
    if values.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(value)
}
fn payload<T: Wire>(text: &str) -> Result<Value, Error> {
    serde_json::to_value(T::from_json(text).map_err(|_| Error::Invalid)?)
        .map_err(|_| Error::Invalid)
}
async fn submit(
    state: Arc<ServiceState>,
    name: &str,
    target: Result<String, Error>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match authorize(&state, request.headers(), true, &trace).await {
        Ok(auth) => auth,
        Err(e) => return e,
    };
    if name == "update_handover" && !request.headers().contains_key("if-match") {
        return native::Failure::Required.response(&trace);
    }
    let result = async {
        let target = target?;
        native::query(request.uri().query(), &[]).map_err(|_| Error::Invalid)?;
        let key = header(request.headers(), "idempotency-key")?
            .ok_or(Error::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) || key.contains('\0') {
            return Err(Error::Invalid);
        }
        let mut preconditions = BTreeMap::new();
        if name == "update_handover" {
            let etag =
                StrongEtag::parse(header(request.headers(), "if-match")?.ok_or(Error::Invalid)?)
                    .map_err(|_| Error::Invalid)?;
            preconditions.insert("if-match".into(), etag.to_string());
        } else if header(request.headers(), "if-match")?.is_some() {
            return Err(Error::Invalid);
        }
        let media = header(request.headers(), "content-type")?.ok_or(Error::MediaType)?;
        if !media
            .split(';')
            .next()
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(Error::MediaType);
        }
        let bytes = to_bytes(request.into_body(), state.settings.max_request_bytes)
            .await
            .map_err(|_| Error::Capacity)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| Error::Invalid)?;
        let payload = match name {
            "create_compatibility_assessment" => {
                payload::<dto::CompatibilityAssessmentRequest>(text)?
            }
            "create_handover" => payload::<dto::CreateHandoverRequest>(text)?,
            _ => payload::<dto::UpdateHandoverRequest>(text)?,
        };
        let request = OperationRequest {
            principal: auth.identity.identity.id.clone(),
            idempotency_key: key,
            identity: RequestIdentity {
                operation_id: name.into(),
                target,
                payload,
                preconditions,
            },
        };
        service(&state)?
            .submit(request, &auth.access, auth.session.server_now)
            .await
    }
    .await;
    match result {
        Ok(record) => operations::accepted(&state, &auth, &record.id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => failure(e, &trace),
    }
}
