use super::{
    ServiceState, TraceId, auth,
    native::{self, Failure},
};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use openmis_compatibility::openbis_7_0::{definitions::DefinitionQuery, records::RecordKind};
use openmis_contracts::{Wire, dto};
use std::sync::Arc;
fn kind(value: &str) -> Result<DefinitionQuery, Failure> {
    let kind = native::kind(value)?;
    if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
        Err(Failure::Unsupported)
    } else {
        Ok(DefinitionQuery::Types(kind))
    }
}
async fn list<T: Wire>(
    state: Arc<ServiceState>,
    query: Result<DefinitionQuery, Failure>,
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
    let raw_query = request.uri().query().map(str::to_owned);
    let result = async {
        let query = query?;
        let parameters = native::query(raw_query.as_deref(), &["limit", "cursor"])?;
        let page = state
            .definitions
            .as_ref()
            .ok_or(Failure::Unavailable)?
            .list::<T>(
                &auth.identity.identity.id,
                auth.session.server_now,
                query,
                native::paging(&parameters)?,
            )
            .await?;
        native::encoded(&page.value, &page.revision)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
async fn detail<T: Wire>(
    state: Arc<ServiceState>,
    target: Result<(DefinitionQuery, String), Failure>,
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
    let raw_query = request.uri().query().map(str::to_owned);
    let result = async {
        native::query(raw_query.as_deref(), &[])?;
        let (query, code) = target?;
        let value = state
            .definitions
            .as_ref()
            .ok_or(Failure::Unavailable)?
            .detail::<T>(
                &auth.identity.identity.id,
                auth.session.server_now,
                query,
                &code,
            )
            .await?;
        native::encoded(&value.value, &value.revision)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
pub(super) async fn types(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    list::<dto::TypePage>(
        state,
        path.map_err(|_| Failure::Invalid)
            .and_then(|Path(k)| kind(&k)),
        request,
    )
    .await
}
pub(super) async fn entity_type(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> Response {
    detail::<dto::EntityType>(
        state,
        path.map_err(|_| Failure::Invalid)
            .and_then(|Path((k, code))| Ok((kind(&k)?, code))),
        request,
    )
    .await
}
pub(super) async fn properties(
    State(state): State<Arc<ServiceState>>,
    request: Request,
) -> Response {
    list::<dto::PropertyDefinitionPage>(state, Ok(DefinitionQuery::Properties), request).await
}
pub(super) async fn vocabularies(
    State(state): State<Arc<ServiceState>>,
    request: Request,
) -> Response {
    list::<dto::VocabularyPage>(state, Ok(DefinitionQuery::Vocabularies), request).await
}
pub(super) async fn property(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    detail::<dto::PropertyDefinition>(
        state,
        path.map(|Path(code)| (DefinitionQuery::Properties, code))
            .map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
pub(super) async fn vocabulary(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    detail::<dto::Vocabulary>(
        state,
        path.map(|Path(code)| (DefinitionQuery::Vocabularies, code))
            .map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
pub(super) async fn terms(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    list::<dto::VocabularyTermPage>(
        state,
        path.map(|Path(code)| DefinitionQuery::Terms(code))
            .map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
