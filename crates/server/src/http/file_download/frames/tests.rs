use super::read_frame;
use openmis_compatibility::openbis_7_0::storage::{NativeDownload, StorageError};

struct File {
    length: u64,
    read_limit: usize,
    calls: Vec<(u64, usize)>,
    fail_at: Option<u64>,
}
impl NativeDownload for File {
    fn len(&self) -> u64 {
        self.length
    }
    fn sha256(&self) -> Option<&str> {
        None
    }
    async fn read_chunk(&mut self, offset: u64, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        assert!(max_bytes <= 65_536);
        self.calls.push((offset, max_bytes));
        if self.fail_at.is_some_and(|at| offset >= at) {
            return Err(StorageError::Unavailable);
        }
        let count = max_bytes
            .min(self.read_limit)
            .min((self.length - offset) as usize);
        Ok((offset..offset + count as u64)
            .map(|p| (p % 251) as u8)
            .collect())
    }
}
#[tokio::test]
async fn bounded_frames_preserve_ranges_and_short_positional_reads() {
    let mut file = File {
        length: 10 * 1024 * 1024 * 1024,
        read_limit: 31_337,
        calls: vec![],
        fail_at: None,
    };
    let mut offset = file.length - 1_048_579;
    let end = file.length;
    for expected in [1_048_576, 3] {
        let frame = read_frame(&mut file, offset, end).await.unwrap();
        assert_eq!(frame.len(), expected);
        assert!(
            frame
                .iter()
                .enumerate()
                .all(|(i, b)| *b == ((offset + i as u64) % 251) as u8)
        );
        offset += frame.len() as u64;
    }
    assert_eq!(offset, end);
    assert!(read_frame(&mut file, end, end).await.is_err());
    assert!(read_frame(&mut file, end, end + 1).await.is_err());
}
#[tokio::test]
async fn a_failed_or_truncated_frame_never_returns_partial_success() {
    let mut file = File {
        length: 1_048_577,
        read_limit: 65_536,
        calls: vec![],
        fail_at: Some(65_536),
    };
    assert!(read_frame(&mut file, 0, 1_048_577).await.is_err());
    assert_eq!(file.calls.len(), 2);
    file.fail_at = None;
    file.read_limit = 0;
    assert!(read_frame(&mut file, 0, 1_048_577).await.is_err());
}

#[tokio::test]
async fn download_memory_observes_allocated_capacity_instead_of_only_payload_length() {
    struct SpareCapacity;
    impl NativeDownload for SpareCapacity {
        fn len(&self) -> u64 {
            1
        }
        fn sha256(&self) -> Option<&str> {
            None
        }
        async fn read_chunk(&mut self, _: u64, _: usize) -> Result<Vec<u8>, StorageError> {
            let mut value = Vec::with_capacity(2 * 1024 * 1024);
            value.push(7);
            Ok(value)
        }
    }
    let result = read_frame(&mut SpareCapacity, 0, 1).await.unwrap();
    assert_eq!(result, [7]);
    assert!(
        crate::services::payload::snapshot().download_per_stream_upper_bound_bytes
            >= 2 * 1024 * 1024 + result.capacity()
    );
}
