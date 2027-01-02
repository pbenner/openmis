//! Durable operation transport. An unregistered target adapter hides its receipts;
//! possessing an operation ID or an old successful receipt grants no native access.
mod representation;
use super::{ServiceState, TraceId, auth, problem};
use crate::auth::sessions::Authenticated;
use axum::{
    body::to_bytes,
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence, StrongEtag},
};
use openmis_coordination::{
    cancellation::{CancellationError, CancellationRequest},
    control::ControlStore,
    inspection::{OperationScope, PublicOperation, PublicOperationQuery},
    jobs::QueuedReceipt,
    operation::{OperationError, OperationLimits, OperationRecord, OperationState},
};
use openmis_domain::authorization::{AccessContext, instance_administrator};
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

// Policy limits, not installation paths. Bound candidate work, decoded receipt
// memory and final responses independently of the HTTP concurrency/deadline limits.
const MAX_SCAN: usize = 1024;
const MAX_RESPONSE: u32 = 8 * 1024 * 1024;
// Proposal receipts retain their complete bundle. The row contains both request
// and result; its inspection bound is separate from the public response bound.
const TRANSFER_ROW_BYTES: u32 = 40 * 1024 * 1024;
const TRANSFER_RESPONSE_BYTES: u32 = 16 * 1024 * 1024;
const PROPOSAL_ROW_BYTES: u32 = 192 * 1024 * 1024;
const PROPOSAL_RESPONSE_BYTES: u32 = 76 * 1024 * 1024;
fn page_limit(state: &ServiceState) -> u32 {
    if state.proposals.is_some() {
        PROPOSAL_RESPONSE_BYTES
    } else if state.transfers.is_some() {
        TRANSFER_RESPONSE_BYTES
    } else {
        MAX_RESPONSE
    }
}
async fn inspection_limit(
    state: &ServiceState,
    scope: &OperationScope,
    id: &str,
) -> Result<u32, Failure> {
    if state.proposals.is_some() || state.transfers.is_some() {
        let kind = store(state)?.public_operation_kind(scope, id).await?;
        if state.proposals.is_some() && kind.as_deref().is_some_and(super::proposals::known) {
            return Ok(PROPOSAL_ROW_BYTES);
        }
        if state.transfers.is_some() && kind.as_deref().is_some_and(super::transfers::known) {
            return Ok(TRANSFER_ROW_BYTES);
        }
    }
    Ok(MAX_RESPONSE)
}

#[derive(Debug)]
pub struct VisibilityError;
/// Implemented by registered canonical adapters. Resolve each target's current
/// placement/visibility, including result references, under publication protection.
/// Unknown kinds, missing targets and denied reads return false; outages return Err.
/// The service itself enforces initiating-principal/instance-administrator scope.
pub trait OperationVisibility: Send + Sync {
    /// Unknown dispatch handlers fail closed. Pending receipts expose no payload,
    /// but retained target scope must still be checked against current permissions.
    fn queued_visible<'a>(
        &'a self,
        _context: &'a AccessContext,
        _request: &'a QueuedReceipt,
        _now: i64,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VisibilityError>> + Send + 'a>> {
        Box::pin(async { Ok(false) })
    }
    fn visible<'a>(
        &'a self,
        context: &'a AccessContext,
        operation: &'a OperationRecord,
        now: i64,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VisibilityError>> + Send + 'a>>;
}
pub(super) enum Failure {
    Invalid,
    NotFound,
    Unavailable,
    Capacity,
    Conflict,
    Precondition,
    Required,
    TooLate,
    MediaType,
}
impl From<OperationError> for Failure {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::Invalid => Self::Invalid,
            OperationError::Capacity => Self::Capacity,
            OperationError::Conflict => Self::Conflict,
            _ => Self::Unavailable,
        }
    }
}
impl From<CancellationError> for Failure {
    fn from(error: CancellationError) -> Self {
        match error {
            CancellationError::Invalid => Self::Invalid,
            CancellationError::Unavailable => Self::Unavailable,
            CancellationError::Conflict => Self::Conflict,
            CancellationError::NotFound => Self::NotFound,
            CancellationError::Precondition => Self::Precondition,
            CancellationError::TooLate => Self::TooLate,
            CancellationError::Capacity => Self::Capacity,
        }
    }
}
impl Failure {
    pub(super) fn response(self, trace: &TraceId) -> Response {
        let (status, code, detail, retryable) = match self {
            Self::Invalid => (
                StatusCode::BAD_REQUEST,
                "invalid_operation_request",
                "The operation request or cursor is invalid.",
                false,
            ),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "The requested resource is unavailable.",
                false,
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "operation_unavailable",
                "Operation status is temporarily unavailable.",
                true,
            ),
            Self::Capacity => (
                StatusCode::SERVICE_UNAVAILABLE,
                "operation_capacity_exceeded",
                "The operation query exceeds the available capacity.",
                true,
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "operation_conflict",
                "The request conflicts with an existing operation.",
                false,
            ),
            Self::Precondition => (
                StatusCode::PRECONDITION_FAILED,
                "revision_mismatch",
                "The operation revision has changed.",
                false,
            ),
            Self::Required => (
                StatusCode::PRECONDITION_REQUIRED,
                "revision_required",
                "If-Match is required.",
                false,
            ),
            Self::TooLate => (
                StatusCode::CONFLICT,
                "cancellation_too_late",
                "The operation already has a durable decision and cannot be cancelled.",
                false,
            ),
            Self::MediaType => (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "A JSON request body is required.",
                false,
            ),
        };
        no_store(problem(status, code, detail, trace, retryable))
    }
}
fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
fn encoded<T: Wire>(value: &T, max_bytes: u32) -> Result<Response, Failure> {
    let json = value.to_json().map_err(|_| Failure::Unavailable)?;
    if json.len() > max_bytes as usize {
        return Err(Failure::Capacity);
    }
    Ok(no_store(
        ([(header::CONTENT_TYPE, "application/json")], json).into_response(),
    ))
}
fn store(state: &ServiceState) -> Result<&ControlStore, Failure> {
    state.control.as_ref().ok_or(Failure::Unavailable)
}
fn scope(authenticated: &Authenticated) -> OperationScope {
    OperationScope {
        principal: authenticated.identity.identity.id.clone(),
        administrator: instance_administrator(
            &authenticated.access,
            authenticated.session.server_now,
        ),
    }
}
async fn visible(
    state: &ServiceState,
    authenticated: &Authenticated,
    receipt: &PublicOperation,
) -> Result<bool, Failure> {
    use openmis_coordination::management::ManagementError;
    store(state)?
        .authorize_receipt_access(receipt.id(), || async {
            let registry = state
                .authentication
                .as_ref()
                .ok_or(ManagementError::Unavailable)?;
            let directory = state
                .identities
                .as_ref()
                .ok_or(ManagementError::Unavailable)?;
            let fresh = match crate::auth::sessions::recheck(
                store(state).map_err(|_| ManagementError::Unavailable)?,
                registry,
                directory,
                authenticated,
            )
            .await
            {
                Ok(v) => v,
                Err(crate::auth::sessions::SessionError::Unavailable) => {
                    return Err(ManagementError::Unavailable);
                }
                Err(_) => return Ok(false),
            };
            let principal = match receipt {
                PublicOperation::Native(r) => &r.principal,
                PublicOperation::Queued(r) => &r.principal,
            };
            let scope = scope(&fresh);
            if principal != &scope.principal && !scope.administrator {
                return Ok(false);
            }
            match visible_in(state, &fresh, receipt).await {
                Ok(visible) => Ok(visible),
                Err(Failure::NotFound) => Ok(false),
                Err(_) => Err(ManagementError::Unavailable),
            }
        })
        .await
        .map_err(|_| Failure::Unavailable)
}
async fn visible_in(
    state: &ServiceState,
    authenticated: &Authenticated,
    receipt: &PublicOperation,
) -> Result<bool, Failure> {
    if let PublicOperation::Native(record) = receipt
        && crate::services::compatibility::known(&record.operation_id)
    {
        let Some(service) = state.compatibility.as_ref() else {
            return Ok(false);
        };
        return match service
            .authorize(&authenticated.access, authenticated.session.server_now)
            .await
        {
            Ok(()) => Ok(true),
            Err(crate::services::compatibility::Error::Forbidden) => Ok(false),
            Err(_) => Err(Failure::Unavailable),
        };
    }
    let original;
    let receipt = match receipt {
        PublicOperation::Native(record) if record.operation_id == "cancel_operation" => {
            original = store(state)?
                .inspect_public_operation(
                    &scope(authenticated),
                    &record.target,
                    inspection_limit(state, &scope(authenticated), &record.target).await?,
                )
                .await?
                .ok_or(Failure::NotFound)?;
            if matches!(&original,PublicOperation::Native(r) if r.operation_id=="cancel_operation")
            {
                return Ok(false);
            }
            &original
        }
        _ => receipt,
    };
    let model_operation = match receipt {
        PublicOperation::Native(record) => super::models::known(&record.operation_id),
        PublicOperation::Queued(request) => super::models::known(&request.job.kind),
    };
    if model_operation {
        let Some(service) = &state.model_reads else {
            return Ok(false);
        };
        if matches!(receipt,PublicOperation::Native(record) if !super::models::receipt_evidence(record))
        {
            return Ok(false);
        }
        return match service
            .authorize(&authenticated.identity.identity.id, true)
            .await
        {
            Ok(()) => Ok(true),
            Err(openmis_compatibility::openbis_7_0::records::ReadError::NotFound) => Ok(false),
            Err(_) => Err(Failure::Unavailable),
        };
    }
    if let PublicOperation::Native(record) = receipt
        && super::processes::known(&record.operation_id)
    {
        let Some(service) = &state.processes else {
            return Ok(false);
        };
        return service
            .receipt_visible(
                &authenticated.identity.identity.id,
                record,
                authenticated.session.server_now,
            )
            .await
            .map_err(|_| Failure::Unavailable);
    }
    if let PublicOperation::Native(record) = receipt
        && super::proposals::known(&record.operation_id)
    {
        let Some(service) = &state.proposals else {
            return Ok(false);
        };
        return service
            .receipt_visible(
                &authenticated.identity.identity.id,
                record,
                authenticated.session.server_now,
            )
            .await
            .map_err(|_| Failure::Unavailable);
    }
    let transfer = match receipt {
        PublicOperation::Native(r) => super::transfers::known(&r.operation_id),
        PublicOperation::Queued(r) => super::transfers::known(&r.job.kind),
    };
    if transfer {
        let Some(service) = &state.transfers else {
            return Ok(false);
        };
        return service
            .visible(
                &authenticated.access.identity.id,
                receipt,
                authenticated.session.server_now,
            )
            .await
            .map_err(|_| Failure::Unavailable);
    }
    let access_operation = match receipt {
        PublicOperation::Native(r) => {
            crate::services::access_mutations::OPERATIONS.contains(&r.operation_id.as_str())
        }
        PublicOperation::Queued(r) => {
            crate::services::access_mutations::OPERATIONS.contains(&r.job.kind.as_str())
        }
    };
    if access_operation {
        let Some(service) = &state.access else {
            return Ok(false);
        };
        return service
            .visible(
                &authenticated.identity.identity.id,
                receipt,
                authenticated.session.server_now,
            )
            .await
            .map_err(|_| Failure::Unavailable);
    }
    if state.standalone.is_some() {
        return Ok(match receipt {
            PublicOperation::Native(r) => {
                r.operation_id == "create_entity"
                    && r.target == crate::services::standalone::COLLECTION
                    && r.principal == authenticated.identity.identity.id
            }
            PublicOperation::Queued(_) => false,
        });
    }
    let Some(policy) = state.operation_visibility.as_ref() else {
        return Ok(false);
    };
    match receipt {
        PublicOperation::Native(record) => {
            policy
                .visible(
                    &authenticated.access,
                    record,
                    authenticated.session.server_now,
                )
                .await
        }
        PublicOperation::Queued(request) => {
            policy
                .queued_visible(
                    &authenticated.access,
                    request,
                    authenticated.session.server_now,
                )
                .await
        }
    }
    .map_err(|_| Failure::Unavailable)
}
async fn inspect(
    state: &ServiceState,
    authenticated: &Authenticated,
    id: &str,
) -> Result<PublicOperation, Failure> {
    if id.is_empty() || id.len() > 512 || id.contains('\0') {
        return Err(Failure::NotFound);
    }
    let record = store(state)?
        .inspect_public_operation(
            &scope(authenticated),
            id,
            inspection_limit(state, &scope(authenticated), id).await?,
        )
        .await?
        .ok_or(Failure::NotFound)?;
    if !visible(state, authenticated, &record).await? {
        return Err(Failure::NotFound);
    }
    Ok(record)
}
fn receipt_encoded(
    record: &PublicOperation,
    trace: &TraceId,
    status: StatusCode,
) -> Result<Response, Failure> {
    let value = representation::public_operation(record, trace)?;
    let max_bytes = match record {
        PublicOperation::Native(r) if super::proposals::known(&r.operation_id) => {
            PROPOSAL_RESPONSE_BYTES
        }
        PublicOperation::Native(r) if super::transfers::known(&r.operation_id) => {
            TRANSFER_RESPONSE_BYTES
        }
        _ => MAX_RESPONSE,
    };
    let mut response = encoded(&value, max_bytes)?;
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"{}\"", record.revision()))
            .map_err(|_| Failure::Unavailable)?,
    );
    if status == StatusCode::ACCEPTED {
        response.headers_mut().insert(
            header::LOCATION,
            HeaderValue::from_str(&format!("/api/v1/operations/{}", record.id()))
                .map_err(|_| Failure::Unavailable)?,
        );
    }
    Ok(response)
}
async fn receipt(
    state: &ServiceState,
    authenticated: &Authenticated,
    record: PublicOperation,
    trace: &TraceId,
    status: StatusCode,
) -> Result<Response, Failure> {
    let slot = state
        .decoding
        .clone()
        .try_acquire_owned()
        .map_err(|_| Failure::Capacity)?;
    let record = Arc::new(record);
    let worker_record = record.clone();
    let worker_trace = trace.clone();
    let response = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        receipt_encoded(&worker_record, &worker_trace, status)
    })
    .await
    .map_err(|_| Failure::Unavailable)??;
    if !visible(state, authenticated, &record).await? {
        return Err(Failure::NotFound);
    }
    Ok(response)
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
    let authenticated = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(error) => return error.response(trace),
    };
    let id = match path {
        Ok(Path(id)) => id,
        Err(_) => return Failure::Invalid.response(trace),
    };
    let result = async {
        let record = inspect(&state, &authenticated, &id).await?;
        receipt(&state, &authenticated, record, trace, StatusCode::OK).await
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
fn query(
    request: &Request,
    scope: OperationScope,
) -> Result<(PublicOperationQuery, Option<String>), Failure> {
    let raw = request.uri().query().unwrap_or_default();
    if raw.len() > 4096 {
        return Err(Failure::Invalid);
    }
    let mut pairs = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(raw.as_bytes()) {
        if !matches!(key.as_ref(), "limit" | "cursor" | "state")
            || pairs.insert(key.into_owned(), value.into_owned()).is_some()
        {
            return Err(Failure::Invalid);
        }
    }
    let limit = pairs
        .remove("limit")
        .map(|v| v.parse::<u32>().map_err(|_| Failure::Invalid))
        .transpose()?
        .unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(Failure::Invalid);
    }
    let state = pairs
        .remove("state")
        .map(|v| {
            serde_json::from_value::<dto::OperationState>(serde_json::Value::String(v.clone()))
                .map(|_| v)
                .map_err(|_| Failure::Invalid)
        })
        .transpose()?;
    Ok((
        PublicOperationQuery {
            scope,
            state,
            limit,
        },
        pairs.remove("cursor"),
    ))
}
pub(super) async fn list(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let authenticated = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(error) => return error.response(trace),
    };
    let (query, cursor) = match query(&request, scope(&authenticated)) {
        Ok(query) => query,
        Err(error) => return error.response(trace),
    };
    let result = async {
        let store = store(&state)?;
        let mut after = match cursor {
            Some(cursor) => Some(
                store
                    .resolve_public_operation_cursor(&query, &cursor)
                    .await?,
            ),
            None => None,
        };
        let mut items = Vec::new();
        let mut last_visible = None;
        let mut scanned = 0;
        let mut size = 0;
        loop {
            let candidates = store
                .public_operation_candidates(&query, after.as_deref(), 200)
                .await?;
            if candidates.is_empty() {
                return encoded(
                    &dto::OperationPage {
                        items,
                        page: dto::PageInfo {
                            next_cursor: Nullable::Null,
                            has_more: false,
                            index_status: Presence::Missing,
                            index_generation: Presence::Missing,
                        },
                    },
                    page_limit(&state),
                );
            }
            for id in candidates {
                scanned += 1;
                if scanned > MAX_SCAN {
                    return Err(Failure::Capacity);
                }
                after = Some(id.clone());
                let Some(record) = store
                    .inspect_public_operation(
                        &query.scope,
                        &id,
                        inspection_limit(&state, &query.scope, &id).await?,
                    )
                    .await?
                else {
                    continue;
                };
                // State may have changed since candidate selection.
                if query
                    .state
                    .as_ref()
                    .is_some_and(|state| state != record.state())
                    || !visible(&state, &authenticated, &record).await?
                {
                    continue;
                }
                if items.len() == query.limit as usize {
                    let cursor = store
                        .public_operation_cursor(
                            &query,
                            last_visible.as_deref().ok_or(Failure::Unavailable)?,
                        )
                        .await?;
                    return encoded(
                        &dto::OperationPage {
                            items,
                            page: dto::PageInfo {
                                next_cursor: Nullable::Value(cursor),
                                has_more: true,
                                index_status: Presence::Missing,
                                index_generation: Presence::Missing,
                            },
                        },
                        page_limit(&state),
                    );
                }
                let value = representation::public_operation(&record, trace)?;
                size += value.to_json().map_err(|_| Failure::Unavailable)?.len();
                if size > page_limit(&state) as usize {
                    return Err(Failure::Capacity);
                }
                items.push(value);
                last_visible = Some(id);
            }
        }
    }
    .await;
    match result {
        Ok(response) => response,
        Err(error) => error.response(trace),
    }
}
fn header<'a>(request: &'a Request, name: &str) -> Result<Option<&'a str>, Failure> {
    let mut values = request.headers().get_all(name).iter();
    let value = values
        .next()
        .map(|value| value.to_str().map_err(|_| Failure::Invalid))
        .transpose()?;
    if values.next().is_some() {
        return Err(Failure::Invalid);
    }
    Ok(value)
}
pub(super) async fn cancel(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let authenticated = match auth::authenticate(&state, request.headers(), true).await {
        Ok(auth) => auth,
        Err(error) => return error.response(&trace),
    };
    let id = match path {
        Ok(Path(id)) => id,
        Err(_) => return Failure::Invalid.response(&trace),
    };
    let result = async {
        inspect(&state, &authenticated, &id).await?;
        let etag = StrongEtag::parse(header(&request, "if-match")?.ok_or(Failure::Required)?)
            .map_err(|_| Failure::Invalid)?;
        let queued = etag.revision().starts_with("q:");
        let revision_text = etag
            .revision()
            .strip_prefix("q:")
            .unwrap_or(etag.revision());
        let revision = revision_text
            .parse::<i64>()
            .map_err(|_| Failure::Precondition)?;
        if revision < 1 || revision.to_string() != revision_text {
            return Err(Failure::Precondition);
        }
        let key = header(&request, "idempotency-key")?
            .ok_or(Failure::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) {
            return Err(Failure::Invalid);
        }
        let media = header(&request, "content-type")?.ok_or(Failure::MediaType)?;
        if !media
            .split(';')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(Failure::MediaType);
        }
        let bytes = to_bytes(request.into_body(), state.settings.max_request_bytes)
            .await
            .map_err(|_| Failure::Invalid)?;
        let input = dto::CancelOperationRequest::from_json(
            std::str::from_utf8(&bytes).map_err(|_| Failure::Invalid)?,
        )
        .map_err(|_| Failure::Invalid)?;
        let scope = scope(&authenticated);
        let cancellation = CancellationRequest {
            principal: scope.principal,
            administrator: scope.administrator,
            target: id,
            expected_revision: revision,
            idempotency_key: key,
            reason: match input.reason {
                Presence::Missing => None,
                Presence::Present(reason) => Some(reason),
            },
        };
        let limits = OperationLimits {
            max_pending: 1024,
            max_request_bytes: u32::try_from(state.settings.max_request_bytes)
                .map_err(|_| Failure::Unavailable)?,
            max_targets: 65536,
        };
        let admission = if queued {
            store(&state)?
                .request_queued_cancellation(cancellation, limits)
                .await?
        } else {
            store(&state)?
                .request_cancellation(cancellation, limits)
                .await?
        };
        let record = PublicOperation::Native(Box::new(admission.operation));
        // A replay, including a pruned receipt, receives the same current-access
        // check as an ordinary GET. Registration itself may already be durable.
        if !visible(&state, &authenticated, &record).await? {
            return Err(Failure::NotFound);
        }
        receipt(&state, &authenticated, record, &trace, StatusCode::ACCEPTED).await
    }
    .await;
    match result {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}

/// Used by mutation routes after durable submission, with the same current-access
/// and representation checks as a later GET, including idempotent replays.
pub(super) async fn accepted(
    state: &ServiceState,
    authenticated: &Authenticated,
    id: &str,
    trace: &TraceId,
) -> Result<Response, Failure> {
    let record = inspect(state, authenticated, id).await?;
    receipt(state, authenticated, record, trace, StatusCode::ACCEPTED).await
}
