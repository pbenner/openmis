use super::mutations::{self, Action};
use super::{
    ServiceState, TraceId, auth,
    native::{self, Failure},
};
use axum::{
    extract::{Path, Request, State, rejection::PathRejection},
    response::Response,
};
use std::sync::Arc;
pub(super) async fn create(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    mutations::submit(
        state,
        Action::Create,
        path.map(|Path(kind)| (Some(kind), None))
            .map_err(|_| Failure::Invalid),
        request,
    )
    .await
}
macro_rules! change {
    ($name:ident,$action:ident) => {
        pub(super) async fn $name(
            State(state): State<Arc<ServiceState>>,
            path: Result<Path<(String, String)>, PathRejection>,
            request: Request,
        ) -> Response {
            mutations::submit(
                state,
                Action::$action,
                path.map(|Path((kind, id))| (Some(kind), Some(id)))
                    .map_err(|_| Failure::Invalid),
                request,
            )
            .await
        }
    };
}
change!(update, Update);
change!(delete, Delete);
change!(restore, Restore);
change!(lifecycle, Lifecycle);

pub(super) async fn list(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, PathRejection>,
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
        let Path(kind) = path.map_err(|_| Failure::Invalid)?;
        let kind = native::kind(&kind)?;
        let query = native::query(
            raw_query.as_deref(),
            &[
                "limit",
                "cursor",
                "query",
                "type_code",
                "location",
                "sort",
                "filters",
            ],
        )?;
        if state.search.is_some() {
            let request = super::search::listing(kind.name(), &query)?;
            return super::search::respond(
                &state,
                &auth.identity.identity.id,
                auth.session.server_now,
                &request,
            )
            .await;
        }
        if query
            .keys()
            .any(|k| !matches!(k.as_str(), "limit" | "cursor"))
        {
            return Err(Failure::Unsupported);
        }
        if let Some(records) = &state.standalone {
            if kind.name() != "spaces" {
                return Err(Failure::Unsupported);
            }
            let page = records
                .spaces(&auth.identity.identity.id, None, native::paging(&query)?)
                .await?;
            return native::encoded(&page.value, &page.revision);
        }
        let page = native::service(&state)?
            .entities(
                &auth.identity.identity.id,
                auth.session.server_now,
                kind,
                native::paging(&query)?,
            )
            .await?;
        native::encoded(&page.value, &page.revision)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
pub(super) async fn get(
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
        native::query(raw_query.as_deref(), &[])?;
        if let Some(records) = &state.standalone {
            if kind.name() != "spaces" {
                return Err(Failure::Unsupported);
            }
            let page = records
                .spaces(
                    &auth.identity.identity.id,
                    Some(&id),
                    crate::services::records::PageRequest {
                        limit: 1,
                        cursor: None,
                    },
                )
                .await?;
            let value = page.value.items.first().ok_or(Failure::NotFound)?;
            return native::encoded(value, &value.revision.0);
        }
        let value = native::service(&state)?
            .detail(
                &auth.identity.identity.id,
                auth.session.server_now,
                kind,
                &id,
            )
            .await?;
        native::encoded(&value, &value.revision.0)
    }
    .await;
    result.unwrap_or_else(|e: Failure| e.response(trace))
}
