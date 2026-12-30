//! Authorized native inventories and bounded positional streams of one pinned file.
use super::{ServiceState, TraceId, auth, file_download, native};
use crate::services::dataset_files::{DatasetFileServices, Download};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::HeaderMap,
    response::Response,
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
async fn authorize(stream: &Stream) -> Result<(), io::Error> {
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
    Ok(())
}
async fn next(mut stream: Stream) -> Result<Option<(Vec<u8>, Stream)>, io::Error> {
    if stream.offset == stream.end {
        return Ok(None);
    }
    authorize(&stream).await?;
    let bytes =
        file_download::read_frame(&mut stream.download.pinned, stream.offset, stream.end).await?;
    // Recheck after assembly too: a revoked session, owner move or publication
    // barrier must discard the whole buffered frame before it reaches the body.
    authorize(&stream).await?;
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
        let range = file_download::header(request.headers(), "range")
            .map_err(|_| StorageError::InvalidPath)?
            .map(str::to_owned);
        let if_range = file_download::header(request.headers(), "if-range")
            .map_err(|_| StorageError::InvalidPath)?
            .map(str::to_owned);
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
    let Some(digest) = download.pinned.sha256().map(str::to_owned) else {
        return failure(StorageError::Unavailable, &trace);
    };
    let representation = match file_download::Representation::new(
        download.pinned.len(),
        digest,
        range.as_deref(),
        if_range.as_deref(),
    ) {
        Ok(value) => value,
        Err(e) => return e.response(&trace),
    };
    let headers = file_download::credentials(request.headers());
    let stream = Stream {
        state,
        headers,
        service,
        dataset,
        download,
        offset: representation.start,
        end: representation.end,
    };
    representation.response(Body::from_stream(futures_util::stream::try_unfold(
        stream, next,
    )))
}
