//! Read-only search transport. This never accepts work into the mutation queue.
use super::{
    ServiceState, TraceId, auth, mutations,
    native::{self, Failure},
};
use crate::search::SearchFailure;
use axum::{
    body::to_bytes,
    extract::{Request, State},
    response::Response,
};
use openmis_contracts::{Wire, dto};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

impl From<SearchFailure> for Failure {
    fn from(error: SearchFailure) -> Self {
        match error {
            SearchFailure::InvalidQuery => Self::InvalidSearch,
            SearchFailure::InvalidCursor => Self::Invalid,
            SearchFailure::StaleCursor => Self::StaleCursor,
            SearchFailure::Unavailable => Self::Unavailable,
            SearchFailure::Capacity => Self::Capacity,
        }
    }
}
pub(super) async fn search(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        native::query(request.uri().query(), &[])?;
        let media =
            mutations::header(request.headers(), "content-type")?.ok_or(Failure::MediaType)?;
        if !media
            .split(';')
            .next()
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(Failure::MediaType);
        }
        let bytes = to_bytes(
            request.into_body(),
            state.settings.max_request_bytes.min(65536),
        )
        .await
        .map_err(|_| Failure::InvalidSearch)?;
        let slot = state
            .decoding
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::Capacity)?;
        let query = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            dto::SearchRequest::from_json(
                std::str::from_utf8(&bytes).map_err(|_| Failure::InvalidSearch)?,
            )
            .map_err(|_| Failure::InvalidSearch)
        })
        .await
        .map_err(|_| Failure::Unavailable)??;
        respond(
            &state,
            &auth.identity.identity.id,
            auth.session.server_now,
            &query,
        )
        .await
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(&trace))
}
pub(super) async fn respond(
    state: &ServiceState,
    actor: &str,
    now: i64,
    query: &dto::SearchRequest,
) -> Result<Response, Failure> {
    let service = state.search.as_ref().ok_or(Failure::Unavailable)?;
    let result = service.search(actor, now, query).await?;
    // A canonical property can be newer than the projection used to select
    // the page. Bind the strong validator to the actual authorized response.
    let json = native::encode_wire(&result.page)?;
    let revision = format!("{}:{:x}", result.revision, Sha256::digest(json.as_bytes()));
    native::encoded_json(json, &revision)
}
pub(super) fn listing(
    kind: &str,
    parameters: &BTreeMap<String, String>,
) -> Result<dto::SearchRequest, Failure> {
    let page = native::paging(parameters)?;
    let mut request = json!({"kinds":[kind],"limit":page.limit});
    if let Some(cursor) = page.cursor {
        request["cursor"] = json!(cursor);
    }
    if let Some(query) = parameters.get("query") {
        request["query"] = json!(query);
    }
    if let Some(sort) = parameters.get("sort") {
        let terms: Vec<dto::SearchRequestSortItem> =
            serde_json::from_str(sort).map_err(|_| Failure::InvalidSearch)?;
        request["sort"] = serde_json::to_value(terms).map_err(|_| Failure::InvalidSearch)?;
    }
    let mut filters = Vec::new();
    if let Some(filter) = parameters.get("filters") {
        let filter =
            dto::FilterExpression::from_json(filter).map_err(|_| Failure::InvalidSearch)?;
        filters.push(serde_json::to_value(filter).map_err(|_| Failure::InvalidSearch)?);
    }
    for field in ["type_code", "location"] {
        if let Some(value) = parameters.get(field) {
            filters.push(json!({"kind":"predicate","field":field,"operator":"eq","value":{"kind":"text","value":value}}));
        }
    }
    if filters.len() == 1 {
        request["filter"] = filters.pop().ok_or(Failure::InvalidSearch)?;
    } else if !filters.is_empty() {
        request["filter"] = json!({"kind":"all","filters":filters});
    }
    dto::SearchRequest::from_json(&request.to_string()).map_err(|_| Failure::InvalidSearch)
}
