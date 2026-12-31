use super::{
    PreparedQuery,
    cursor::{CursorError, Cursors},
    projection::ProjectionReader,
};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use openmis_coordination::{
    control::ControlStore,
    search::{Readiness, SearchError},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchFailure {
    InvalidQuery,
    InvalidCursor,
    StaleCursor,
    Unavailable,
    Capacity,
}
pub struct SearchView {
    pub page: dto::EntityPage,
    pub revision: String,
}
pub struct SearchServices {
    control: ControlStore,
    reader: ProjectionReader,
    cursors: Cursors,
}
impl SearchServices {
    /// Current derived-index state. A failed observation cannot advertise readiness.
    pub async fn readiness(&self) -> dto::CapabilitiesSearchIndexState {
        match self.control.search_readiness().await {
            Ok(Readiness::Ready(_)) => dto::CapabilitiesSearchIndexState::Ready,
            Ok(Readiness::Rebuilding) => dto::CapabilitiesSearchIndexState::Rebuilding,
            Ok(Readiness::Unavailable) | Err(_) => dto::CapabilitiesSearchIndexState::Unavailable,
        }
    }

    pub fn new(
        control: ControlStore,
        installation: String,
        reader: ProjectionReader,
    ) -> Result<Self, SearchFailure> {
        let cursors = Cursors::new(control.clone(), installation).map_err(cursor_error)?;
        Ok(Self {
            control,
            reader,
            cursors,
        })
    }
    pub async fn search(
        &self,
        actor: &str,
        now: i64,
        request: &dto::SearchRequest,
    ) -> Result<SearchView, SearchFailure> {
        let binding =
            PreparedQuery::request_binding(request).map_err(|_| SearchFailure::InvalidQuery)?;
        self.cursors
            .validate_binding(&binding)
            .map_err(|_| SearchFailure::InvalidQuery)?;
        self.reader
            .authorize(actor, now)
            .await
            .map_err(|_| SearchFailure::Unavailable)?;
        let readiness = match PreparedQuery::properties(request) {
            Some(fields) => self.control.search_readiness_for(&fields).await,
            None => self.control.search_readiness().await,
        };
        let stamp = match readiness.map_err(|error| match error {
            SearchError::Invalid => SearchFailure::InvalidQuery,
            _ => SearchFailure::Unavailable,
        })? {
            Readiness::Ready(stamp) => stamp,
            state => {
                if let Presence::Present(token) = &request.cursor {
                    let generation = self
                        .control
                        .search_generation()
                        .await
                        .map_err(|_| SearchFailure::Unavailable)?;
                    self.cursors
                        .validate_pending(actor, &binding, generation.as_deref(), token)
                        .await
                        .map_err(cursor_error)?;
                }
                return Ok(incomplete(if state == Readiness::Rebuilding {
                    dto::PageInfoIndexStatus::Rebuilding
                } else {
                    dto::PageInfoIndexStatus::Unavailable
                }));
            }
        };
        let after = match &request.cursor {
            Presence::Present(token) => Some(
                self.cursors
                    .restore_binding(actor, &binding, &stamp.generation, token)
                    .await
                    .map_err(cursor_error)?,
            ),
            Presence::Missing => None,
        };
        let schema = self
            .control
            .search_schema(&stamp)
            .await
            .map_err(|_| SearchFailure::Unavailable)?;
        let query =
            PreparedQuery::new(request, &schema).map_err(|_| SearchFailure::InvalidQuery)?;
        self.cursors
            .validate_query(&query)
            .map_err(|_| SearchFailure::InvalidQuery)?;
        let result = self
            .reader
            .page(actor, now, &stamp, &query, &schema, after.as_ref())
            .await
            .map_err(|e| match e {
                SearchError::Capacity => SearchFailure::Capacity,
                SearchError::Stale if after.is_some() => SearchFailure::StaleCursor,
                _ => SearchFailure::Unavailable,
            })?;
        let next = match result.next {
            Some(position) => Some(
                self.cursors
                    .save(actor, &query, &stamp.generation, position)
                    .await
                    .map_err(cursor_error)?,
            ),
            None => None,
        };
        self.control
            .search_recheck(&stamp)
            .await
            .map_err(|_| SearchFailure::Unavailable)?;
        Ok(SearchView {
            page: dto::EntityPage {
                items: result.items,
                page: dto::PageInfo {
                    has_more: next.is_some(),
                    next_cursor: next.map_or(Nullable::Null, Nullable::Value),
                    index_status: Presence::Present(dto::PageInfoIndexStatus::Ready),
                    index_generation: Presence::Present(stamp.generation.clone()),
                },
            },
            revision: format!(
                "search:{}:{}:{}:{}",
                stamp.generation, stamp.epoch, stamp.publication_revision, stamp.projection_step
            ),
        })
    }
}
fn incomplete(status: dto::PageInfoIndexStatus) -> SearchView {
    let revision = match status {
        dto::PageInfoIndexStatus::Rebuilding => "search:rebuilding",
        _ => "search:unavailable",
    }
    .into();
    SearchView {
        page: dto::EntityPage {
            items: vec![],
            page: dto::PageInfo {
                has_more: false,
                next_cursor: Nullable::Null,
                index_status: Presence::Present(status),
                index_generation: Presence::Missing,
            },
        },
        revision,
    }
}
fn cursor_error(e: CursorError) -> SearchFailure {
    match e {
        CursorError::Invalid => SearchFailure::InvalidCursor,
        CursorError::Stale => SearchFailure::StaleCursor,
        CursorError::Capacity => SearchFailure::Capacity,
        CursorError::Unavailable => SearchFailure::Unavailable,
    }
}
