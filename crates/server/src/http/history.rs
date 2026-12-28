use super::{
    ServiceState, TraceId, auth,
    native::{self, Failure},
};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use std::sync::Arc;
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
        let kind = native::kind(&kind)?;
        native::id(&id)?;
        let query = native::query(raw_query.as_deref(), &["limit", "cursor"])?;
        let page = native::service(&state)?
            .history(
                &auth.identity.identity.id,
                auth.session.server_now,
                kind,
                &id,
                native::paging(&query)?,
            )
            .await?;
        native::encoded(&page.value, &page.revision)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
