use super::mutations::{self, Action};
use super::{
    ServiceState, TraceId, auth,
    native::{self, Failure},
};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use openmis_compatibility::openbis_7_0::{records::RecordKind, relations::Direction};
use openmis_domain::{
    metadata::definitions::EntityKind,
    relations::{Endpoint, RelationKind},
};
use std::sync::Arc;
pub(super) async fn create(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    mutations::submit(state, Action::CreateRelation, Ok((None, None)), request).await
}
pub(super) async fn delete(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    mutations::submit(
        state,
        Action::DeleteRelation,
        path.map(|Path(id)| (None, Some(id)))
            .map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
pub(super) async fn list(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(value) => value,
        Err(e) => return e.response(trace),
    };
    let raw_query = request.uri().query().map(str::to_owned);
    let result = async {
        let Path((kind, id)) = path.map_err(|_| Failure::Invalid)?;
        native::id(&id)?;
        let kind = match native::kind(&kind)? {
            RecordKind::Collections => EntityKind::Collection,
            RecordKind::Objects => EntityKind::Object,
            RecordKind::Datasets => EntityKind::Dataset,
            _ => return Err(Failure::Unsupported),
        };
        let query = native::query(
            raw_query.as_deref(),
            &["limit", "cursor", "direction", "relation_kind"],
        )?;
        let direction = match query.get("direction").map(String::as_str) {
            None | Some("both") => Direction::Both,
            Some("incoming") => Direction::Incoming,
            Some("outgoing") => Direction::Outgoing,
            _ => return Err(Failure::Invalid),
        };
        let relation_kind = match query.get("relation_kind").map(String::as_str) {
            None => None,
            Some("semantic_reference") => Some(RelationKind::SemanticReference),
            Some("parent_child") => Some(RelationKind::ParentChild),
            _ => return Err(Failure::Invalid),
        };
        let page = native::service(&state)?
            .relations(
                &auth.identity.identity.id,
                auth.session.server_now,
                Endpoint { kind, id },
                direction,
                relation_kind,
                native::paging(&query)?,
            )
            .await?;
        native::encoded(&page.value, &page.revision)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
