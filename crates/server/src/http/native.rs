//! Shared transport validation; no native SQL or deployment settings.
use super::{ServiceState, TraceId, problem};
use crate::services::{
    records::{PageRequest, RecordServices},
    representation::RepresentationError,
};
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use openmis_compatibility::openbis_7_0::records::{ReadError, RecordKind};
use openmis_contracts::{Wire, values::StrongEtag};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Invalid,
    NotFound,
    Unavailable,
    Capacity,
    StaleCursor,
    Unsupported,
    InvalidSearch,
    UnsupportedContext,
    Conflict,
    Required,
    MediaType,
    Closed,
}
impl From<ReadError> for Failure {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Invalid => Self::Invalid,
            ReadError::NotFound => Self::NotFound,
            ReadError::Unavailable => Self::Unavailable,
            ReadError::Capacity => Self::Capacity,
            ReadError::StaleCursor => Self::StaleCursor,
        }
    }
}
impl From<RepresentationError> for Failure {
    fn from(_: RepresentationError) -> Self {
        Self::Unavailable
    }
}
impl Failure {
    pub(super) fn response(self, trace: &TraceId) -> Response {
        let (status, code, detail, retryable) = match self {
            Self::Invalid => (
                StatusCode::BAD_REQUEST,
                "invalid_native_request",
                "The request, page limit, or cursor is invalid.",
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
                "native_read_unavailable",
                "The canonical resource is temporarily unavailable.",
                true,
            ),
            Self::Capacity => (
                StatusCode::SERVICE_UNAVAILABLE,
                "native_read_capacity",
                "The query exceeds the available read capacity.",
                true,
            ),
            Self::StaleCursor => (
                StatusCode::CONFLICT,
                "stale_cursor",
                "The canonical view changed. Restart pagination.",
                false,
            ),
            Self::Unsupported => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "unsupported_native_query",
                "This query option is not supported by the active native profile.",
                false,
            ),
            Self::InvalidSearch => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_search_query",
                "The search fields, operators, values or expression limits are invalid.",
                false,
            ),
            Self::UnsupportedContext => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "unsupported_process_context",
                "Guided record submission is not enabled on this server.",
                false,
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "request_conflict",
                "The idempotency key already identifies different input.",
                false,
            ),
            Self::Required => (
                StatusCode::PRECONDITION_REQUIRED,
                "revision_required",
                "If-Match is required.",
                false,
            ),
            Self::MediaType => (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "A JSON request body is required.",
                false,
            ),
            Self::Closed => (
                StatusCode::SERVICE_UNAVAILABLE,
                "write_admission_closed",
                "Mutation admission is not available in this installation state.",
                true,
            ),
        };
        let mut response = problem(status, code, detail, trace, retryable);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}
pub(super) fn service(state: &ServiceState) -> Result<&RecordServices, Failure> {
    state.records.as_deref().ok_or(Failure::Unavailable)
}
pub(super) fn kind(value: &str) -> Result<RecordKind, Failure> {
    match value {
        "spaces" => Ok(RecordKind::Spaces),
        "projects" => Ok(RecordKind::Projects),
        "collections" => Ok(RecordKind::Collections),
        "objects" => Ok(RecordKind::Objects),
        "datasets" => Ok(RecordKind::Datasets),
        _ => Err(Failure::NotFound),
    }
}
pub(super) fn id(value: &str) -> Result<(), Failure> {
    if value.is_empty() || value.len() > 512 || value.contains('\0') {
        Err(Failure::Invalid)
    } else {
        Ok(())
    }
}
pub(super) fn query(
    raw: Option<&str>,
    allowed: &[&str],
) -> Result<BTreeMap<String, String>, Failure> {
    let raw = raw.unwrap_or("");
    if raw.len() > 8192 {
        return Err(Failure::Invalid);
    }
    let bytes = raw.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && (i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit())
        {
            return Err(Failure::Invalid);
        }
    }
    let mut result = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        if !allowed.contains(&key.as_ref())
            || value.contains('\0')
            || result
                .insert(key.into_owned(), value.into_owned())
                .is_some()
        {
            return Err(Failure::Invalid);
        }
    }
    Ok(result)
}
pub(super) fn paging(query: &BTreeMap<String, String>) -> Result<PageRequest, Failure> {
    let limit = match query.get("limit") {
        Some(value) => value
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=200).contains(n) && n.to_string() == *value)
            .ok_or(Failure::Invalid)?,
        None => 50,
    };
    Ok(PageRequest {
        limit,
        cursor: query.get("cursor").cloned(),
    })
}
pub(super) fn encoded<T: Wire>(value: &T, revision: &str) -> Result<Response, Failure> {
    encoded_json(encode_wire(value)?, revision)
}
pub(super) fn encode_wire<T: Wire>(value: &T) -> Result<String, Failure> {
    let json = value.to_json().map_err(|_| Failure::Unavailable)?;
    if json.len() > 8 * 1024 * 1024 {
        return Err(Failure::Capacity);
    }
    Ok(json)
}
pub(super) fn encoded_json(json: String, revision: &str) -> Result<Response, Failure> {
    let etag = StrongEtag::from_revision(revision).map_err(|_| Failure::Unavailable)?;
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        json,
    )
        .into_response();
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&etag.to_string()).map_err(|_| Failure::Unavailable)?,
    );
    Ok(response)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queries_reject_ambiguous_limits_duplicates_unknowns_and_bad_encoding() {
        for raw in [
            "limit=0",
            "limit=201",
            "limit=01",
            "limit=-1",
            "limit=1&limit=2",
            "unknown=1",
            "cursor=%",
            "cursor=%00",
        ] {
            let result = query(Some(raw), &["limit", "cursor"]).and_then(|q| paging(&q));
            assert!(result.is_err(), "{raw}");
        }
        assert_eq!(
            paging(&query(Some("limit=2"), &["limit"]).unwrap())
                .unwrap()
                .limit,
            2
        );
    }
}
