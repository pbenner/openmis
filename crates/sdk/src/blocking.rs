//! Opt-in blocking clients. Use the async client from inside an async runtime.
//!
//! An owned runtime keeps pooled connections and download readers alive after a
//! method returns. Readers retain that runtime even if their client is dropped.
mod operations;
pub mod transfers;
use crate::{ClientOptions, Error, Result, UploadStream, dto};
use std::{
    future::Future,
    io::{Cursor, Read},
    sync::Arc,
};

pub(crate) struct RuntimeOwner(Option<tokio::runtime::Runtime>);
impl RuntimeOwner {
    fn run<T>(&self, future: impl Future<Output = Result<T>>) -> Result<T> {
        outside_runtime()?;
        self.0
            .as_ref()
            .expect("Owned runtime is live until drop")
            .block_on(future)
    }
}
impl Drop for RuntimeOwner {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

pub struct Client {
    pub(crate) inner: crate::Client,
    pub(crate) runtime: Arc<RuntimeOwner>,
}

impl Client {
    pub fn new(endpoint: &str, options: ClientOptions) -> Result<Self> {
        outside_runtime()?;
        Self::with_async(crate::Client::new(endpoint, options)?)
    }
    pub fn with_transport(
        endpoint: &str,
        options: ClientOptions,
        transport: reqwest::Client,
    ) -> Result<Self> {
        outside_runtime()?;
        Self::with_async(crate::Client::with_transport(endpoint, options, transport)?)
    }
    fn with_async(inner: crate::Client) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|_| Error::Configuration("blocking runtime"))?;
        Ok(Self {
            inner,
            runtime: Arc::new(RuntimeOwner(Some(runtime))),
        })
    }
    pub fn wait_operation(
        &self,
        id: &str,
        options: &crate::helpers::WaitOptions,
    ) -> Result<dto::OperationResult> {
        self.run(self.inner.wait_operation(id, options))
    }
    pub fn negotiate(&self) -> Result<dto::Capabilities> {
        self.run(self.inner.negotiate())
    }
    pub(crate) fn run<T>(&self, future: impl Future<Output = Result<T>>) -> Result<T> {
        self.runtime.run(future)
    }
}

pub struct DownloadStream {
    stream: crate::DownloadStream,
    runtime: Arc<RuntimeOwner>,
    pending: Cursor<Vec<u8>>,
}

impl DownloadStream {
    pub(crate) fn new(stream: crate::DownloadStream, runtime: Arc<RuntimeOwner>) -> Self {
        Self {
            stream,
            runtime,
            pending: Cursor::new(Vec::new()),
        }
    }
    pub fn length(&self) -> u64 {
        self.stream.length
    }
    pub fn content_range(&self) -> Option<&str> {
        self.stream.content_range.as_deref()
    }
    pub fn etag(&self) -> Option<&str> {
        self.stream.etag.as_deref()
    }
}

impl Read for DownloadStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        outside_runtime().map_err(std::io::Error::other)?;
        if buffer.is_empty() {
            return Ok(0);
        }
        let available = self.pending.read(buffer)?;
        if available > 0 {
            return Ok(available);
        }
        self.pending = Cursor::new(Vec::new());
        match self
            .runtime
            .run(self.stream.next_chunk())
            .map_err(std::io::Error::other)?
        {
            Some(bytes) => {
                self.pending = Cursor::new(bytes);
                self.pending.read(buffer)
            }
            None => Ok(0),
        }
    }
}

pub(crate) fn outside_runtime() -> Result<()> {
    if tokio::runtime::Handle::try_current().is_ok() {
        Err(Error::Configuration(
            "blocking client cannot run on an async runtime thread",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn upload_input(body: Box<dyn Read + Send>, length: u64) -> Result<UploadStream> {
    outside_runtime()?;
    if length == 0 || length > 8 * 1024 * 1024 {
        return Err(Error::InvalidChunk);
    }
    Ok(Box::pin(BlockingReader(body)))
}

struct BlockingReader(Box<dyn Read + Send>);
impl tokio::io::AsyncRead for BlockingReader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        // Only the ordinary calling thread polls this adapter in Runtime::block_on.
        // One chunk is buffered by the shared async upload implementation.
        match self.0.read(buffer.initialize_unfilled()) {
            Ok(length) => {
                buffer.advance(length);
                std::task::Poll::Ready(Ok(()))
            }
            Err(error) => std::task::Poll::Ready(Err(error)),
        }
    }
}
