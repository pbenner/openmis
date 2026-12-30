//! HTTP frames are independent of positional storage read sizes. Authorization
//! surrounds each frame; storage identity is still checked on every small read.
use openmis_compatibility::openbis_7_0::storage::NativeDownload;
use std::io;

// One frame plus one scratch read remains below the 16 MiB per-stream payload
// budget. Backpressure admits only one frame at a time; no whole-file allocation.
const FRAME_BYTES: usize = 1_048_576;
const READ_BYTES: usize = 65_536;

pub(in crate::http) async fn read_frame(
    file: &mut impl NativeDownload,
    offset: u64,
    end: u64,
) -> Result<Vec<u8>, io::Error> {
    let unavailable = || io::Error::other("Pinned content is unavailable");
    if offset >= end || end > file.len() {
        return Err(unavailable());
    }
    let length = (end - offset).min(FRAME_BYTES as u64) as usize;
    let mut frame = Vec::with_capacity(length);
    crate::services::payload::download_frame(frame.capacity(), 0);
    while frame.len() < length {
        let count = (length - frame.len()).min(READ_BYTES);
        let bytes = file
            .read_chunk(offset + frame.len() as u64, count)
            .await
            .map_err(|_| unavailable())?;
        crate::services::payload::download_frame(frame.capacity(), bytes.capacity());
        if bytes.is_empty() || bytes.len() > count {
            return Err(unavailable());
        }
        frame.extend_from_slice(&bytes);
    }
    Ok(frame)
}

#[cfg(test)]
mod tests;
