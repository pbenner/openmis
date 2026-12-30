//! Transfer transport separates bounded JSON control requests from streaming chunks.
mod stream;
use super::{
    ServiceState, TraceId, auth, durable,
    mutations::{header, job_error},
    native, operations,
};
use axum::{
    body::to_bytes,
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_coordination::{
    jobs::Submission,
    operation::{OperationRequest, RequestIdentity},
    transfers::{Error, StopError},
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) enum Failure {
    Store(Error),
    Native(native::Failure),
    Operation(operations::Failure),
    Length,
    TooLarge,
    MediaType,
    Manifest,
}
impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Store(e)
    }
}
impl From<native::Failure> for Failure {
    fn from(e: native::Failure) -> Self {
        Self::Native(e)
    }
}
impl From<operations::Failure> for Failure {
    fn from(e: operations::Failure) -> Self {
        Self::Operation(e)
    }
}
impl From<StopError> for Failure {
    fn from(e: StopError) -> Self {
        match e {
            StopError::Transfer(e) => Self::Store(e),
            StopError::TooLate => Self::Operation(operations::Failure::TooLate),
        }
    }
}
impl Failure {
    fn response(self, trace: &TraceId) -> Response {
        use axum::http::{HeaderValue, StatusCode, header::CACHE_CONTROL};
        let mut response = match self {
            Self::Native(e) => e.response(trace),
            Self::Operation(e) => e.response(trace),
            Self::Store(Error::Invalid) => native::Failure::Invalid.response(trace),
            Self::Store(Error::NotFound) => native::Failure::NotFound.response(trace),
            Self::Store(Error::Conflict) => native::Failure::Conflict.response(trace),
            Self::Store(Error::Precondition) => operations::Failure::Precondition.response(trace),
            Self::Store(Error::StaleCursor) => native::Failure::StaleCursor.response(trace),
            Self::Store(Error::Capacity) => native::Failure::Capacity.response(trace),
            Self::Store(Error::Unavailable | Error::StaleOwner) => {
                native::Failure::Unavailable.response(trace)
            }
            Self::Store(Error::Expired) => super::problem(
                StatusCode::CONFLICT,
                "transfer_expired",
                "The staging transfer has expired.",
                trace,
                false,
            ),
            Self::Length => super::problem(
                StatusCode::LENGTH_REQUIRED,
                "chunk_length_required",
                "Content-Length is required for a chunk upload.",
                trace,
                false,
            ),
            Self::TooLarge => super::problem(
                StatusCode::PAYLOAD_TOO_LARGE,
                "chunk_too_large",
                "A chunk cannot exceed 8 MiB.",
                trace,
                false,
            ),
            Self::MediaType => super::problem(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "A chunk requires application/octet-stream.",
                trace,
                false,
            ),
            Self::Manifest => super::problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_transfer_manifest",
                "The transfer paths, file keys, lengths or target values are invalid.",
                trace,
                false,
            ),
        };
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}
fn service(state: &ServiceState) -> Result<&dyn crate::services::transfers::TransferApi, Failure> {
    state
        .transfers
        .as_deref()
        .ok_or(native::Failure::Closed.into())
}
fn path(path: Result<Path<String>, PathRejection>) -> Result<String, Failure> {
    let Path(id) = path.map_err(|_| native::Failure::Invalid)?;
    native::id(&id)?;
    Ok(id)
}
pub(super) fn known(name: &str) -> bool {
    matches!(
        name,
        "create_transfer" | "cancel_transfer" | "finalize_transfer"
    )
}
pub(super) async fn create(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), true).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        let operation = durable::request::<dto::CreateTransferRequest>(
            &state,
            auth.access.identity.id.clone(),
            ("create_transfer", "transfers".into()),
            false,
            8_388_608,
            request,
        )
        .await?;
        let admission = service(&state)?
            .create(operation, auth.session.server_now)
            .await
            .map_err(|error| match error {
                Error::Invalid => Failure::Manifest,
                other => Failure::Store(other),
            })?;
        Ok::<_, Failure>(
            operations::accepted(&state, &auth, &admission.operation.id, &trace).await?,
        )
    }
    .await;
    result.unwrap_or_else(|e| e.response(&trace))
}
pub(super) async fn get(
    State(state): State<Arc<ServiceState>>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async move {
        let id = path(id)?;
        native::query(request.uri().query(), &[])?;
        let value = service(&state)?
            .get(&auth.access.identity.id, &id, auth.session.server_now)
            .await?;
        let json = value.to_json().map_err(|_| native::Failure::Unavailable)?;
        if json.len() > 16 * 1024 * 1024 {
            return Err(native::Failure::Capacity.into());
        }
        Ok::<_, Failure>(native::encoded_json(json, &value.revision.0)?)
    }
    .await;
    result.unwrap_or_else(|e| e.response(&trace))
}
pub(super) async fn list(
    State(state): State<Arc<ServiceState>>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async move {
        let id = path(id)?;
        let page = native::paging(&native::query(request.uri().query(), &["limit", "cursor"])?)?;
        let result = service(&state)?
            .list(&auth.access.identity.id, &id, page, auth.session.server_now)
            .await?;
        Ok::<_, Failure>(native::encoded(&result.value, &result.revision)?)
    }
    .await;
    result.unwrap_or_else(|e| e.response(&trace))
}
pub(super) async fn cancel(
    State(state): State<Arc<ServiceState>>,
    id: Result<Path<String>, PathRejection>,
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
    let result = async {
        let id = path(id)?;
        native::query(request.uri().query(), &[])?;
        let key = header(request.headers(), "idempotency-key")?
            .ok_or(native::Failure::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) || key.contains('\0') {
            return Err(native::Failure::Invalid.into());
        }
        let etag = StrongEtag::parse(
            header(request.headers(), "if-match")?.ok_or(native::Failure::Required)?,
        )
        .map_err(|_| native::Failure::Invalid)?;
        if !to_bytes(request.into_body(), 1)
            .await
            .map_err(|_| native::Failure::Invalid)?
            .is_empty()
        {
            return Err(native::Failure::Invalid.into());
        }
        let operation = OperationRequest {
            principal: auth.access.identity.id.clone(),
            idempotency_key: key,
            identity: RequestIdentity {
                operation_id: "cancel_transfer".into(),
                target: format!("transfer:{id}"),
                payload: serde_json::json!({}),
                preconditions: BTreeMap::from([("if-match".into(), etag.to_string())]),
            },
        };
        let admission = service(&state)?
            .cancel(operation, auth.session.server_now)
            .await?;
        Ok::<_, Failure>(
            operations::accepted(&state, &auth, &admission.operation.id, &trace).await?,
        )
    }
    .await;
    result.unwrap_or_else(|e| e.response(&trace))
}
pub(super) async fn finalize(
    State(state): State<Arc<ServiceState>>,
    id: Result<Path<String>, PathRejection>,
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
    let result = async {
        let id = path(id)?;
        let mut operation = durable::request::<dto::FinalizeTransferRequest>(
            &state,
            auth.access.identity.id.clone(),
            ("finalize_transfer", format!("transfer:{id}")),
            true,
            8_388_608,
            request,
        )
        .await?;
        let revision = operation
            .identity
            .preconditions
            .remove(&operation.identity.target)
            .ok_or(native::Failure::Invalid)?;
        operation.identity.preconditions.insert(
            "if-match".into(),
            StrongEtag::from_revision(&revision)
                .map_err(|_| native::Failure::Invalid)?
                .to_string(),
        );
        let queue = state
            .transfer_queue
            .as_ref()
            .ok_or(native::Failure::Closed)?;
        let identity = |s| match s {
            Submission::Job(r) => r.id,
            Submission::ExistingOperation(r) => r.id,
        };
        if let Some(old) = queue.lookup_request(&operation).await.map_err(job_error)? {
            return Ok(identity(old));
        }
        let targets = match service(&state)?
            .finalize(&operation, auth.session.server_now)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                if let Some(old) = queue.lookup_request(&operation).await.map_err(job_error)? {
                    return Ok(identity(old));
                }
                return Err(e.into());
            }
        };
        Ok::<_, Failure>(identity(
            queue
                .submit_visible(operation, targets)
                .await
                .map_err(job_error)?,
        ))
    }
    .await;
    match result {
        Ok(id) => operations::accepted(&state, &auth, &id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => e.response(&trace),
    }
}
pub(super) use stream::put;
