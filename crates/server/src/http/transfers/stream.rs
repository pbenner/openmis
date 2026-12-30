//! Pull-based body adapter. At most one transport frame and a 64 KiB slice are
//! retained here; the chunk sink has its own two-buffer queue and concurrency cap.
use super::*;
use axum::{
    body::{BodyDataStream, Bytes},
    http::{HeaderMap, StatusCode},
};
use futures_util::{Stream, StreamExt};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, ReadBuf};
struct Input {
    state: Arc<ServiceState>,
    headers: HeaderMap,
    actor: String,
    body: BodyDataStream,
    pending: Bytes,
    received: u64,
    size: u64,
}
async fn next(mut input: Input) -> io::Result<Option<(Bytes, Input)>> {
    let auth = auth::authenticate(&input.state, &input.headers, true)
        .await
        .map_err(|_| io::Error::other("Current upload session unavailable"))?;
    if auth.access.identity.id != input.actor {
        return Err(io::Error::other("Upload identity changed"));
    }
    while input.pending.is_empty() {
        let Some(frame) = input.body.next().await else {
            return if input.received == input.size {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Incomplete chunk",
                ))
            };
        };
        let frame =
            frame.map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Interrupted chunk"))?;
        crate::services::payload::upload_frame(frame.len());
        input.received = input
            .received
            .checked_add(frame.len() as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid chunk length"))?;
        if input.received > input.size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Oversized chunk",
            ));
        }
        input.pending = frame;
        if input.pending.is_empty() {
            tokio::task::yield_now().await;
        }
    }
    let count = input.pending.len().min(65_536);
    Ok(Some((input.pending.split_to(count), input)))
}
struct Reader {
    stream: Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>,
    pending: Bytes,
}
impl AsyncRead for Reader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if output.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            if !self.pending.is_empty() {
                let size = self.pending.len().min(output.remaining());
                output.put_slice(&self.pending.split_to(size));
                return Poll::Ready(Ok(()));
            }
            match self.stream.as_mut().poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(e)),
                Poll::Ready(Some(Ok(bytes))) => self.pending = bytes,
            }
        }
    }
}
fn unsigned(value: &str) -> Result<u64, Failure> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == value)
        .ok_or(native::Failure::Invalid.into())
}
pub(in crate::http) async fn put(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), true).await {
        Ok(v) => v,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        let Path((id, index)) = path.map_err(|_| native::Failure::Invalid)?;
        native::id(&id)?;
        let index = unsigned(&index)?;
        native::query(request.uri().query(), &[])?;
        // Fixed-length framing avoids ambiguous length or digest sources.
        for name in [
            "transfer-encoding",
            "content-encoding",
            "if-match",
            "idempotency-key",
        ] {
            if header(request.headers(), name)?.is_some() {
                return Err(native::Failure::Invalid.into());
            }
        }
        let size = unsigned(header(request.headers(), "content-length")?.ok_or(Failure::Length)?)?;
        if size == 0 {
            return Err(native::Failure::Invalid.into());
        }
        if size > openmis_domain::transfer::CHUNK_BYTES {
            return Err(Failure::TooLarge);
        }
        if !header(request.headers(), "content-type")?
            .is_some_and(|s| s.eq_ignore_ascii_case("application/octet-stream"))
        {
            return Err(Failure::MediaType);
        }
        let sha = header(request.headers(), "x-chunk-sha256")?
            .ok_or(native::Failure::Invalid)?
            .to_owned();
        if sha.len() != 64
            || !sha
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(native::Failure::Invalid.into());
        }
        let service = service(&state)?;
        let chunk = service
            .chunk(
                &auth.access.identity.id,
                &id,
                index,
                size,
                sha,
                auth.session.server_now,
            )
            .await?;
        let (parts, body) = request.into_parts();
        let stream = futures_util::stream::try_unfold(
            Input {
                state: state.clone(),
                headers: parts.headers,
                actor: auth.access.identity.id.clone(),
                body: body.into_data_stream(),
                pending: Bytes::new(),
                received: 0,
                size,
            },
            next,
        );
        let reader = Reader {
            stream: Box::pin(stream),
            pending: Bytes::new(),
        };
        service
            .put(&auth.access.identity.id, &id, &chunk, Box::new(reader))
            .await?;
        Ok::<_, Failure>(axum::response::IntoResponse::into_response((
            StatusCode::NO_CONTENT,
            [("cache-control", "no-store")],
        )))
    }
    .await;
    result.unwrap_or_else(|e| e.response(&trace))
}
