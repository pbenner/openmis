use super::{ServiceState, models};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use std::sync::Arc;
pub(super) async fn list(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    models::read(state, Ok(models::Read::Catalog), request).await
}
pub(super) async fn detail(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    models::read(
        state,
        path.map(|Path(id)| models::Read::Release(id))
            .map_err(|_| super::native::Failure::Invalid),
        request,
    )
    .await
}
