//! Shared HTTP byte-range representation for pinned dataset and mutable files.
mod frames;
#[path = "dataset_files/ranges.rs"]
mod ranges;
use super::{TraceId, native, problem};
use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
pub(super) use frames::read_frame;

pub(super) struct Representation {
    pub start: u64,
    pub end: u64,
    length: u64,
    partial: bool,
    digest: String,
    etag: String,
}
pub(super) enum Error {
    Invalid,
    Unsatisfied(u64),
}
impl Error {
    pub fn response(self, trace: &TraceId) -> Response {
        match self {
            Self::Invalid => native::Failure::Invalid.response(trace),
            Self::Unsatisfied(length) => {
                let mut response = problem(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    "range_not_satisfiable",
                    "The requested single byte range is unavailable.",
                    trace,
                    false,
                );
                response.headers_mut().insert(
                    header::CONTENT_RANGE,
                    format!("bytes */{length}").parse().unwrap(),
                );
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
                response
            }
        }
    }
}
pub(super) fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Error> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str().map_err(|_| Error::Invalid))
        .transpose()?;
    if values.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(value)
}
pub(super) fn credentials(headers: &HeaderMap) -> HeaderMap {
    let mut selected = HeaderMap::new();
    for key in [header::AUTHORIZATION, header::COOKIE, header::ORIGIN] {
        if let Some(value) = headers.get(&key) {
            selected.insert(key, value.clone());
        }
    }
    selected
}
impl Representation {
    pub fn new(
        length: u64,
        digest: String,
        range: Option<&str>,
        if_range: Option<&str>,
    ) -> Result<Self, Error> {
        let etag = format!("\"sha256:{digest}\"");
        let selection = ranges::select(length, range, if_range, &etag).map_err(|e| match e {
            ranges::RangeError::Invalid => Error::Invalid,
            ranges::RangeError::Unsatisfied => Error::Unsatisfied(length),
        })?;
        Ok(Self {
            start: selection.start,
            end: selection.end,
            partial: selection.partial,
            length,
            digest,
            etag,
        })
    }
    pub fn response(self, body: Body) -> Response {
        let mut response = (
            if self.partial {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            },
            body,
        )
            .into_response();
        for (name, value) in [
            (header::CONTENT_TYPE, "application/octet-stream".into()),
            (header::CACHE_CONTROL, "no-store".into()),
            (header::ACCEPT_RANGES, "bytes".into()),
            (header::CONTENT_LENGTH, (self.end - self.start).to_string()),
            (header::ETAG, self.etag),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (
                axum::http::HeaderName::from_static("x-content-sha256"),
                self.digest,
            ),
        ] {
            response.headers_mut().insert(name, value.parse().unwrap());
        }
        if self.partial {
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes {}-{}/{}", self.start, self.end - 1, self.length)
                    .parse()
                    .unwrap(),
            );
        }
        response
    }
}
