//! Bounded individual chunks and owned download responses; dropping a response closes it.
use crate::{Error, Result};
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncReadExt};

pub type UploadStream = Pin<Box<dyn AsyncRead + Send>>;

#[derive(Clone, Copy, Debug)]
pub struct ByteRange {
    pub start: u64,
    pub end_inclusive: Option<u64>,
}

impl ByteRange {
    pub(crate) fn header(self) -> Result<String> {
        if self.end_inclusive.is_some_and(|end| end < self.start) {
            return Err(Error::InvalidRange);
        }
        Ok(format!(
            "bytes={}-{}",
            self.start,
            self.end_inclusive
                .map(|n| n.to_string())
                .unwrap_or_default()
        ))
    }
}

pub struct DownloadStream {
    response: Option<reqwest::Response>,
    pub length: u64,
    pub content_range: Option<String>,
    pub etag: Option<String>,
    received: u64,
    operation: &'static str,
}

impl DownloadStream {
    pub(crate) fn new(
        response: reqwest::Response,
        range: Option<ByteRange>,
        operation: &'static str,
    ) -> Result<Self> {
        let length = response.content_length().ok_or(Error::InvalidRange)?;
        let headers = response.headers();
        if headers
            .get("content-encoding")
            .is_some_and(|value| value != "identity")
        {
            return Err(Error::InvalidRange);
        }
        if headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            != Some("application/octet-stream")
        {
            return Err(Error::Protocol {
                schema: "Content-Type",
                path: String::new(),
            });
        }
        let content_range = headers
            .get("content-range")
            .map(|v| v.to_str().map(str::to_owned))
            .transpose()
            .map_err(|_| Error::InvalidRange)?;
        if let Some(requested) = range {
            let value = content_range
                .as_deref()
                .and_then(|s| s.strip_prefix("bytes "))
                .ok_or(Error::InvalidRange)?;
            let (bounds, total) = value.split_once('/').ok_or(Error::InvalidRange)?;
            let (first, last) = bounds.split_once('-').ok_or(Error::InvalidRange)?;
            let parse = |s: &str| s.parse::<u64>().map_err(|_| Error::InvalidRange);
            let (first, last, total) = (parse(first)?, parse(last)?, parse(total)?);
            if response.status() != 206
                || first != requested.start
                || last >= total
                || last < first
                || last.checked_sub(first).and_then(|n| n.checked_add(1)) != Some(length)
                || last != requested.end_inclusive.unwrap_or(total - 1).min(total - 1)
            {
                return Err(Error::InvalidRange);
            }
        } else if response.status() != 200 || content_range.is_some() {
            return Err(Error::InvalidRange);
        }
        let etag = headers
            .get("etag")
            .map(|v| v.to_str().map(str::to_owned))
            .transpose()
            .map_err(|_| Error::InvalidRange)?;
        Ok(Self {
            response: Some(response),
            length,
            content_range,
            etag,
            received: 0,
            operation,
        })
    }

    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        loop {
            let Some(response) = &mut self.response else {
                return Ok(None);
            };
            let chunk = match response.chunk().await {
                Ok(chunk) => chunk,
                Err(error) => {
                    self.response = None;
                    return Err(if error.is_timeout() {
                        Error::Timeout {
                            operation: self.operation,
                        }
                    } else {
                        Error::Transport {
                            operation: self.operation,
                        }
                    });
                }
            };
            match chunk {
                Some(bytes) => {
                    if bytes.is_empty() {
                        continue;
                    }
                    let length = bytes.len() as u64;
                    if bytes.len() > 8 * 1024 * 1024
                        || self
                            .received
                            .checked_add(length)
                            .is_none_or(|n| n > self.length)
                    {
                        self.response = None;
                        return Err(Error::InvalidRange);
                    }
                    self.received += length;
                    return Ok(Some(bytes.to_vec()));
                }
                None => {
                    self.response = None;
                    if self.received != self.length {
                        return Err(Error::InvalidRange);
                    }
                    return Ok(None);
                }
            }
        }
    }
}

pub(crate) async fn upload(body: UploadStream, length: u64, sha256: &str) -> Result<reqwest::Body> {
    if length == 0
        || length > 8 * 1024 * 1024
        || sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::InvalidChunk);
    }
    let mut bytes = Vec::with_capacity(length as usize + 1);
    body.take(length + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| Error::InvalidChunk)?;
    if bytes.len() as u64 != length {
        return Err(Error::InvalidChunk);
    }
    Ok(reqwest::Body::from(bytes))
}
