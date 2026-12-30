//! Access administration transport. Every read uses canonical authorization;
//! accepted changes are dispatched by the durable native worker.
use super::{
    ServiceState, TraceId, auth, mutations,
    native::{self, Failure},
    operations, problem,
};
use crate::services::access::{AccessFailure, AccessServices};
use axum::{
    body::to_bytes,
    extract::{Path, Request, State, rejection::PathRejection},
    http::StatusCode,
    response::Response,
};
use openmis_compatibility::openbis_7_0::{
    access_mutations::AccessKind, access_records::AccessQuery,
};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_coordination::operation::{OperationRequest, RequestIdentity};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

fn service(state: &ServiceState) -> Result<&AccessServices, AccessFailure> {
    state.access.as_deref().ok_or(AccessFailure::Unavailable)
}
fn failure(error: AccessFailure, trace: &TraceId) -> Response {
    let (status, code, detail, retryable) = match error {
        AccessFailure::Invalid => (
            StatusCode::BAD_REQUEST,
            "invalid_access_request",
            "The access request is invalid.",
            false,
        ),
        AccessFailure::NotFound => (
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
            false,
        ),
        AccessFailure::Forbidden => (
            StatusCode::FORBIDDEN,
            "forbidden",
            "This action requires current native access rights.",
            false,
        ),
        AccessFailure::Precondition => (
            StatusCode::PRECONDITION_FAILED,
            "precondition_failed",
            "The resource changed. Reload it before applying this change.",
            false,
        ),
        AccessFailure::Conflict => (
            StatusCode::CONFLICT,
            "request_conflict",
            "The request conflicts with an existing operation or resource.",
            false,
        ),
        AccessFailure::StaleCursor => (
            StatusCode::CONFLICT,
            "stale_cursor",
            "The directory changed. Restart pagination.",
            false,
        ),
        AccessFailure::Capacity => (
            StatusCode::SERVICE_UNAVAILABLE,
            "access_capacity",
            "The query exceeds the available capacity.",
            true,
        ),
        AccessFailure::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "access_unavailable",
            "Access administration is temporarily unavailable.",
            true,
        ),
    };
    problem(status, code, detail, trace, retryable)
}
#[derive(Clone, Copy)]
enum Read {
    List(AccessKind),
    Detail(AccessKind),
    Memberships,
    Roles,
}
async fn read(
    state: Arc<ServiceState>,
    route: Read,
    path: Result<Option<String>, Failure>,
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
    let path = match path {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    if let Some(id) = &path
        && let Err(e) = native::id(id)
    {
        return e.response(&trace);
    }
    let allowed: &[&str] = match route {
        Read::Detail(_) => &[],
        Read::List(AccessKind::Grant) => &["limit", "cursor", "subject_id"],
        _ => &["limit", "cursor"],
    };
    let query = match native::query(request.uri().query(), allowed) {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let page = match native::paging(&query) {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        let service = service(&state)?;
        let actor = &auth.identity.identity.id;
        let now = auth.session.server_now;
        match route {
            Read::Detail(kind) => {
                service
                    .detail(
                        actor,
                        now,
                        kind,
                        path.as_deref().ok_or(AccessFailure::Invalid)?,
                    )
                    .await
            }
            Read::List(kind) => {
                service
                    .list(
                        actor,
                        now,
                        AccessQuery {
                            kind,
                            group_id: None,
                            subject_id: query.get("subject_id").cloned(),
                        },
                        page,
                    )
                    .await
            }
            Read::Memberships => {
                service
                    .list(
                        actor,
                        now,
                        AccessQuery {
                            kind: AccessKind::Membership,
                            group_id: path,
                            subject_id: None,
                        },
                        page,
                    )
                    .await
            }
            Read::Roles => service.roles(actor, now, page).await,
        }
    }
    .await;
    match result {
        Ok(value) => native::encoded_json(value.value.to_string(), &value.revision)
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => failure(e, &trace),
    }
}
macro_rules! lists { ($($name:ident:$kind:ident),* $(,)?)=>{$(pub(super) async fn $name(State(state):State<Arc<ServiceState>>,request:Request)->Response{read(state,Read::List(AccessKind::$kind),Ok(None),request).await})*}; }
lists! {list_identities:Identity,list_groups:Group,list_grants:Grant}
macro_rules! details { ($($name:ident:$kind:ident),* $(,)?)=>{$(pub(super) async fn $name(State(state):State<Arc<ServiceState>>,path:Result<Path<String>,PathRejection>,request:Request)->Response{read(state,Read::Detail(AccessKind::$kind),path.map(|Path(id)|Some(id)).map_err(|_|Failure::Invalid),request).await})*}; }
details! {get_identity:Identity,get_group:Group}
pub(super) async fn list_memberships(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    read(
        state,
        Read::Memberships,
        path.map(|Path(id)| Some(id)).map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
pub(super) async fn list_roles(
    State(state): State<Arc<ServiceState>>,
    request: Request,
) -> Response {
    read(state, Read::Roles, Ok(None), request).await
}

fn body<T: Wire>(text: &str) -> Result<Value, Failure> {
    serde_json::to_value(T::from_json(text).map_err(|_| Failure::Invalid)?)
        .map_err(|_| Failure::Unavailable)
}
fn payload(operation: &str, bytes: &[u8]) -> Result<Value, Failure> {
    if operation.starts_with("delete_") {
        return if bytes.is_empty() {
            Ok(json!({}))
        } else {
            Err(Failure::Invalid)
        };
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Failure::Invalid)?;
    match operation {
        "create_identity" => body::<dto::CreateIdentityRequest>(text),
        "update_identity" => body::<dto::UpdateIdentityRequest>(text),
        "create_group" => body::<dto::GroupRequest>(text),
        "update_group" => body::<dto::GroupPatch>(text),
        "create_membership" => body::<dto::CreateMembershipRequest>(text),
        "create_grant" => body::<dto::CreateGrantRequest>(text),
        _ => Err(Failure::Invalid),
    }
}
async fn submit(
    state: Arc<ServiceState>,
    operation: &'static str,
    target: Result<String, Failure>,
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
    let parsed = async {
        let target = target?;
        native::id(&target)?;
        native::query(request.uri().query(), &[])?;
        let key = mutations::header(request.headers(), "idempotency-key")?
            .ok_or(Failure::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) || key.contains('\0') {
            return Err(Failure::Invalid);
        }
        let supplied = mutations::header(request.headers(), "if-match")?;
        let mut preconditions = BTreeMap::new();
        if operation.starts_with("create_") {
            if supplied.is_some() {
                return Err(Failure::Invalid);
            }
        } else {
            let etag = StrongEtag::parse(supplied.ok_or(Failure::Required)?)
                .map_err(|_| Failure::Invalid)?;
            if etag.revision().is_empty() {
                return Err(Failure::Invalid);
            }
            preconditions.insert("if-match".into(), etag.to_string());
        }
        if !operation.starts_with("delete_") {
            let media =
                mutations::header(request.headers(), "content-type")?.ok_or(Failure::MediaType)?;
            if !media
                .split(';')
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
            {
                return Err(Failure::MediaType);
            }
        }
        let bytes = to_bytes(
            request.into_body(),
            state.settings.max_request_bytes.min(65_536),
        )
        .await
        .map_err(|_| Failure::Capacity)?;
        let permit = state
            .decoding
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::Capacity)?;
        let payload = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            payload(operation, &bytes)
        })
        .await
        .map_err(|_| Failure::Unavailable)??;
        Ok(OperationRequest {
            principal: auth.identity.identity.id.clone(),
            idempotency_key: key,
            identity: RequestIdentity {
                operation_id: operation.into(),
                target,
                payload,
                preconditions,
            },
        })
    }
    .await;
    let input = match parsed {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let Some(queue) = &state.access_queue else {
        return Failure::Closed.response(&trace);
    };
    let result = async {
        service(&state)?
            .submit(queue, input, auth.session.server_now)
            .await
    }
    .await;
    match result {
        Ok(id) => operations::accepted(&state, &auth, &id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => failure(e, &trace),
    }
}
macro_rules! creates { ($($name:ident:$target:literal),* $(,)?)=>{$(pub(super) async fn $name(State(state):State<Arc<ServiceState>>,request:Request)->Response{submit(state,stringify!($name),Ok($target.into()),request).await})*}; }
creates! {create_identity:"access:identities",create_group:"access:groups",create_grant:"access:grants"}
macro_rules! changes { ($($name:ident:$kind:ident),* $(,)?)=>{$(pub(super) async fn $name(State(state):State<Arc<ServiceState>>,path:Result<Path<String>,PathRejection>,request:Request)->Response{let target=path.map_err(|_|Failure::Invalid).and_then(|Path(id)|{native::id(&id)?;Ok(crate::services::access_mutations::commands::target(AccessKind::$kind,&id))});submit(state,stringify!($name),target,request).await})*}; }
changes! {update_identity:Identity,delete_identity:Identity,update_group:Group,delete_group:Group,create_membership:Group,delete_membership:Membership,delete_grant:Grant}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn access_payloads_reject_ambiguous_or_unexpected_input() {
        assert!(payload("create_group", br#"{"code":"GROUP","code":"OTHER"}"#).is_err());
        assert!(payload("create_grant",br#"{"subject":{"kind":"identity","id":"2"},"role":"ADMIN","scope":{"kind":"instance"},"implicit_admin":true}"#).is_err());
        assert!(payload("delete_group", b"{}").is_err());
        assert_eq!(payload("delete_group", b"").unwrap(), json!({}));
    }
}
