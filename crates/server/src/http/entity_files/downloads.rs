use super::*;
use crate::{
    http::file_download,
    services::entity_files::{EntityFileServices, FileDownload},
};
use axum::{body::Body, http::HeaderMap};
use openmis_compatibility::openbis_7_0::storage::NativeDownload;
use std::io;

struct Stream {
    state: Arc<ServiceState>,
    headers: HeaderMap,
    service: Arc<EntityFileServices>,
    download: FileDownload,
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
            &stream.download,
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
        file_download::read_frame(&mut stream.download.file.pinned, stream.offset, stream.end)
            .await?;
    // Recheck after assembly too: a revoked session, owner move or publication
    // barrier must discard the whole buffered frame before it reaches the body.
    authorize(&stream).await?;
    stream.offset += bytes.len() as u64;
    Ok(Some((bytes, stream)))
}
pub(in crate::http) async fn download(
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
    let parsed = (|| {
        let Path(id) = path.map_err(|_| native::Failure::Invalid)?;
        native::id(&id)?;
        let query = native::query(request.uri().query(), &["version"])?;
        let version = query.get("version").cloned();
        if let Some(version) = &version {
            native::id(version)?;
        }
        let range = file_download::header(request.headers(), "range")
            .map_err(|_| native::Failure::Invalid)?
            .map(str::to_owned);
        let if_range = file_download::header(request.headers(), "if-range")
            .map_err(|_| native::Failure::Invalid)?
            .map(str::to_owned);
        Ok::<_, native::Failure>((id, version, range, if_range))
    })();
    let (id, version, range, if_range) = match parsed {
        Ok(p) => p,
        Err(e) => return e.response(&trace),
    };
    let Some(service) = state.entity_files.clone() else {
        return failure(StorageError::Unavailable, &trace);
    };
    let download = match service
        .download(
            &auth.access.identity.id,
            auth.session.server_now,
            &id,
            version.as_deref(),
        )
        .await
    {
        Ok(d) => d,
        Err(e) => return failure(e, &trace),
    };
    let Some(digest) = download.file.pinned.sha256().map(str::to_owned) else {
        return failure(StorageError::Unavailable, &trace);
    };
    let representation = match file_download::Representation::new(
        download.file.pinned.len(),
        digest,
        range.as_deref(),
        if_range.as_deref(),
    ) {
        Ok(r) => r,
        Err(e) => return e.response(&trace),
    };
    let headers = file_download::credentials(request.headers());
    let stream = Stream {
        state,
        headers,
        service,
        download,
        offset: representation.start,
        end: representation.end,
    };
    representation.response(Body::from_stream(futures_util::stream::try_unfold(
        stream, next,
    )))
}
