use super::*;
use crate::services::payload::{Lease, Meter};
use openmis_coordination::storage_participant::StagedFile;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use tokio::{io::AsyncReadExt, sync::mpsc};
/// Fixed stream buffers and a two-item queue bound payload memory independently
/// of file length. Each producer, consumer and in-flight item also owns a buffer.
const BUFFER_BYTES: usize = 65_536;
pub(super) struct Payload {
    bytes: Vec<u8>,
    _lease: Lease,
}
impl Payload {
    fn new(bytes: Vec<u8>, meter: &Meter) -> Self {
        let lease = meter.retain(bytes.capacity());
        Self {
            bytes,
            _lease: lease,
        }
    }
}
impl AsRef<[u8]> for Payload {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}
pub(super) enum Message<T> {
    Item(T),
    End,
}
pub(super) fn reference(chunk: &AcceptedChunk) -> StagedFile {
    StagedFile {
        token: chunk.staging_token.clone(),
        size_bytes: chunk.chunk.size_bytes,
        sha256: chunk.sha256.clone(),
    }
}
pub(super) async fn receive<R: AsyncRead + Unpin>(
    mut reader: R,
    size: u64,
    expected: &str,
    sink: Option<mpsc::Sender<Message<Payload>>>,
    meter: Meter,
) -> Result<(), Error> {
    let mut buffer = [0; BUFFER_BYTES];
    let _buffer_lease = meter.retain(std::mem::size_of_val(&buffer));
    let mut bytes = 0u64;
    let mut digest = Sha256::new();
    loop {
        let count = reader.read(&mut buffer).await.map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidData {
                Error::Invalid
            } else {
                Error::Unavailable
            }
        })?;
        if count == 0 {
            break;
        }
        bytes = bytes.checked_add(count as u64).ok_or(Error::Invalid)?;
        if bytes > size {
            return Err(Error::Invalid);
        }
        digest.update(&buffer[..count]);
        if let Some(sink) = &sink {
            sink.send(Message::Item(Payload::new(
                buffer[..count].to_vec(),
                &meter,
            )))
            .await
            .map_err(|_| Error::Unavailable)?;
        }
    }
    if bytes != size || format!("{:x}", digest.finalize()) != expected {
        return Err(Error::Invalid);
    }
    if let Some(sink) = sink {
        sink.send(Message::End)
            .await
            .map_err(|_| Error::Unavailable)?;
    }
    Ok(())
}
pub(super) struct Bytes {
    receiver: mpsc::Receiver<Message<Payload>>,
    pending: std::io::Cursor<Payload>,
    meter: Meter,
    ended: bool,
}
impl Bytes {
    pub(super) fn new(receiver: mpsc::Receiver<Message<Payload>>, meter: Meter) -> Self {
        Self {
            receiver,
            pending: std::io::Cursor::new(Payload::new(Vec::new(), &meter)),
            meter,
            ended: false,
        }
    }
}
impl Read for Bytes {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.meter.observe_external(buffer.len());
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            let count = Read::read(&mut self.pending, buffer)?;
            if count != 0 {
                return Ok(count);
            }
            if self.ended {
                return Ok(0);
            }
            match self.receiver.blocking_recv() {
                Some(Message::Item(bytes)) => self.pending = std::io::Cursor::new(bytes),
                Some(Message::End) => self.ended = true,
                None => return Err(io::Error::other("Interrupted transfer stream")),
            }
        }
    }
}
pub(super) struct Parts {
    receiver: mpsc::Receiver<Message<StagedFile>>,
    ended: bool,
}
impl Parts {
    pub(super) fn new(receiver: mpsc::Receiver<Message<StagedFile>>) -> Self {
        Self {
            receiver,
            ended: false,
        }
    }
}
impl Iterator for Parts {
    type Item = Result<StagedFile, StorageError>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.ended {
            return None;
        }
        match self.receiver.blocking_recv() {
            Some(Message::Item(part)) => Some(Ok(part)),
            Some(Message::End) => {
                self.ended = true;
                None
            }
            None => {
                self.ended = true;
                Some(Err(StorageError::Unavailable))
            }
        }
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[tokio::test]
    async fn interrupted_real_stream_releases_all_pending_buffers() {
        let meter = Meter::new();
        let observed = meter.clone();
        let (sender, receiver) = mpsc::channel(2);
        let input = vec![3_u8; 8 * 65_536];
        let expected = format!("{:x}", Sha256::digest(&input));
        let task = tokio::spawn(async move {
            receive(
                input.as_slice(),
                input.len() as u64,
                &expected,
                Some(sender),
                meter,
            )
            .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while observed.current() < 4 * 65_536 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        drop(receiver);
        assert!(task.await.unwrap().is_err());
        assert_eq!(observed.current(), 0);
        assert_eq!(observed.upper_bound(), 4 * 65_536);
    }
}
