//! Authorized native inventories and bounded positional streams of one pinned file.
mod ranges;
use super::{ServiceState, TraceId, auth, native, problem};
use crate::services::dataset_files::{DatasetFileServices, Download};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use openmis_compatibility::openbis_7_0::storage::{NativeDownload, StorageError};
use std::{io, sync::Arc};

fn failure(error: StorageError, trace: &TraceId) -> Response {
    let translated = match error {
        StorageError::InvalidPath | StorageError::InvalidConfiguration => native::Failure::Invalid,
        StorageError::NotFound => native::Failure::NotFound,
        StorageError::Capacity => native::Failure::Capacity,
        StorageError::StaleCursor => native::Failure::StaleCursor,
        StorageError::Unsupported => native::Failure::Unsupported,
        StorageError::IdentityMismatch | StorageError::Unavailable => native::Failure::Unavailable,
    };
    translated.response(trace)
}
fn service(state: &ServiceState) -> Result<Arc<DatasetFileServices>, StorageError> {
    state.dataset_files.clone().ok_or(StorageError::Unavailable)
}
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, StorageError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str().map_err(|_| StorageError::InvalidPath))
        .transpose()?;
    if values.next().is_some() {
        return Err(StorageError::InvalidPath);
    }
    Ok(value)
}
pub(super) async fn list(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(e) => return e.response(&trace),
    };
    let id = match path {
        Ok(Path(id)) if native::id(&id).is_ok() => id,
        _ => return failure(StorageError::InvalidPath, &trace),
    };
    let page = match native::query(request.uri().query(), &["limit", "cursor"])
        .and_then(|q| native::paging(&q))
    {
        Ok(page) => page,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        service(&state)?
            .list(&auth.access.identity.id, auth.session.server_now, &id, page)
            .await
    }
    .await;
    match result {
        Ok(page) => {
            native::encoded(&page.value, &page.revision).unwrap_or_else(|e| e.response(&trace))
        }
        Err(e) => failure(e, &trace),
    }
}
struct Stream {
    state: Arc<ServiceState>,
    headers: HeaderMap,
    service: Arc<DatasetFileServices>,
    dataset: String,
    download: Download,
    offset: u64,
    end: u64,
}
fn unavailable() -> io::Error {
    io::Error::other("Pinned content or current authorization is unavailable")
}
async fn next(mut stream: Stream) -> Result<Option<(Vec<u8>, Stream)>, io::Error> {
    if stream.offset == stream.end {
        return Ok(None);
    }
    let auth = auth::authenticate(&stream.state, &stream.headers, false)
        .await
        .map_err(|_| unavailable())?;
    stream
        .service
        .authorize_stream(
            &auth.access.identity.id,
            auth.session.server_now,
            &stream.dataset,
        )
        .await
        .map_err(|_| unavailable())?;
    let count = (stream.end - stream.offset).min(65_536) as usize;
    let bytes = stream
        .download
        .pinned
        .read_chunk(stream.offset, count)
        .await
        .map_err(|_| unavailable())?;
    if bytes.is_empty() || bytes.len() > count {
        return Err(unavailable());
    }
    stream.offset += bytes.len() as u64;
    Ok(Some((bytes, stream)))
}
pub(super) async fn download(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), false).await {
        Ok(auth) => auth,
        Err(e) => return e.response(&trace),
    };
    let parsed = (|| {
        let Path((dataset, file)) = path.map_err(|_| StorageError::InvalidPath)?;
        native::id(&dataset).map_err(|_| StorageError::InvalidPath)?;
        native::id(&file).map_err(|_| StorageError::InvalidPath)?;
        native::query(request.uri().query(), &[]).map_err(|_| StorageError::InvalidPath)?;
        let range = header(request.headers(), "range")?.map(str::to_owned);
        let if_range = header(request.headers(), "if-range")?.map(str::to_owned);
        Ok::<_, StorageError>((dataset, file, range, if_range))
    })();
    let (dataset, file, range, if_range) = match parsed {
        Ok(value) => value,
        Err(e) => return failure(e, &trace),
    };
    let service = match service(&state) {
        Ok(s) => s,
        Err(e) => return failure(e, &trace),
    };
    let download = match service
        .download(
            &auth.access.identity.id,
            auth.session.server_now,
            &dataset,
            &file,
        )
        .await
    {
        Ok(d) => d,
        Err(e) => return failure(e, &trace),
    };
    let length = download.pinned.len();
    let Some(digest) = download.pinned.sha256().map(str::to_owned) else {
        return failure(StorageError::Unavailable, &trace);
    };
    let etag = format!("\"sha256:{digest}\"");
    let selection = match ranges::select(length, range.as_deref(), if_range.as_deref(), &etag) {
        Ok(selection) => selection,
        Err(ranges::RangeError::Invalid) => return failure(StorageError::InvalidPath, &trace),
        Err(ranges::RangeError::Unsatisfied) => {
            let mut response = problem(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range_not_satisfiable",
                "The requested single byte range is unavailable.",
                &trace,
                false,
            );
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{length}").parse().unwrap(),
            );
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            return response;
        }
    };
    let mut headers = HeaderMap::new();
    for key in [header::AUTHORIZATION, header::COOKIE, header::ORIGIN] {
        if let Some(value) = request.headers().get(&key) {
            headers.insert(key, value.clone());
        }
    }
    let stream = Stream {
        state,
        headers,
        service,
        dataset,
        download,
        offset: selection.start,
        end: selection.end,
    };
    let body = Body::from_stream(futures_util::stream::try_unfold(stream, next));
    let status = if selection.partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let mut response = (status, body).into_response();
    for (name, value) in [
        (header::CONTENT_TYPE, "application/octet-stream".into()),
        (header::CACHE_CONTROL, "no-store".into()),
        (header::ACCEPT_RANGES, "bytes".into()),
        (
            header::CONTENT_LENGTH,
            (selection.end - selection.start).to_string(),
        ),
        (header::ETAG, etag),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        (
            axum::http::HeaderName::from_static("x-content-sha256"),
            digest,
        ),
    ] {
        response.headers_mut().insert(name, value.parse().unwrap());
    }
    if selection.partial {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes {}-{}/{}", selection.start, selection.end - 1, length)
                .parse()
                .unwrap(),
        );
    }
    response
}
