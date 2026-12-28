//! Pinned 7.0.0 QueuePersister header. Consumed serialized records remain before
//! firstRecord. Never deserialize commands or infer pending work from file size.
use super::HandoverError;
use crate::storage_participant::filesystem::Directory;
use rustix::fs::{Mode, OFlags};
use std::{io::Read, os::unix::fs::MetadataExt, path::Path};

fn pending(header: &[u8], length: u64) -> Result<bool, HandoverError> {
    if header.len() != 12 || !(12..=i32::MAX as u64).contains(&length) {
        return Err(HandoverError::Incomplete);
    }
    let word = |offset| {
        i32::from_be_bytes(
            header[offset..offset + 4]
                .try_into()
                .expect("bounded header word"),
        )
    };
    let (magic, first, last) = (word(0), word(4), word(8));
    if magic != -123_456_789 || first < 12 || last < first || last as u64 > length {
        return Err(HandoverError::Incomplete);
    }
    Ok(first != last)
}
pub(super) fn inspect(path: &Path) -> Result<bool, HandoverError> {
    let parent = path.parent().ok_or(HandoverError::Invalid)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(HandoverError::Invalid)?;
    let root = Directory::open_read_root(parent).map_err(|_| HandoverError::Unavailable)?;
    // QueuePersister's replacement/backup files are not ignored. A failed
    // persist or legacy format needs native/operator recovery before handover.
    let entries = rustix::fs::Dir::read_from(&*root.fd).map_err(|_| HandoverError::Unavailable)?;
    for entry in entries {
        let entry = entry.map_err(|_| HandoverError::Unavailable)?;
        let entry = entry
            .file_name()
            .to_str()
            .map_err(|_| HandoverError::Incomplete)?;
        if !matches!(entry, "." | "..") && entry != name {
            return Err(HandoverError::Incomplete);
        }
    }
    let mut file = root
        .file(name, OFlags::RDONLY, Mode::empty())
        .map_err(|_| HandoverError::Incomplete)?;
    let before = file.metadata().map_err(|_| HandoverError::Unavailable)?;
    if !before.is_file() || before.nlink() != 1 {
        return Err(HandoverError::Incomplete);
    }
    let mut header = [0; 12];
    file.read_exact(&mut header)
        .map_err(|_| HandoverError::Incomplete)?;
    let result = pending(&header, before.len())?;
    let after = file.metadata().map_err(|_| HandoverError::Unavailable)?;
    let current = std::fs::symlink_metadata(path).map_err(|_| HandoverError::Unavailable)?;
    if (
        before.dev(),
        before.ino(),
        before.len(),
        before.mtime(),
        before.mtime_nsec(),
    ) != (
        after.dev(),
        after.ino(),
        after.len(),
        after.mtime(),
        after.mtime_nsec(),
    ) || (after.dev(), after.ino()) != (current.dev(), current.ino())
    {
        return Err(HandoverError::WrongIdentity);
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn header(magic: i32, first: i32, last: i32) -> Vec<u8> {
        [magic, first, last]
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect()
    }
    #[test]
    fn fresh_and_consumed_native_queues_are_empty_without_deserializing_commands() {
        assert_eq!(pending(&header(-123_456_789, 12, 12), 12), Ok(false));
        let observed: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../../fixtures/openbis-7.0.0/queue-observations.json"
        ))
        .unwrap();
        assert_eq!(
            pending(
                &header(
                    -123_456_789,
                    observed["first_record"].as_i64().unwrap() as i32,
                    observed["last_record"].as_i64().unwrap() as i32
                ),
                observed["bytes"].as_u64().unwrap()
            ),
            Ok(false)
        );
        assert_eq!(pending(&header(-123_456_789, 12, 100), 100), Ok(true));
    }
    #[test]
    fn corrupt_or_incomplete_queue_headers_never_establish_settlement() {
        for (magic, first, last, length) in [
            (0, 12, 12, 12),
            (-123_456_789, -1, 12, 12),
            (-123_456_789, 12, 0, 12),
            (-123_456_789, 20, 16, 20),
            (-123_456_789, 12, 100, 99),
        ] {
            assert_eq!(
                pending(&header(magic, first, last), length),
                Err(HandoverError::Incomplete)
            );
        }
        assert_eq!(pending(&[0; 11], 12), Err(HandoverError::Incomplete));
    }
    #[test]
    fn consumed_records_are_preserved_and_a_replacement_file_blocks_activation() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("openmis-native-queue-{nonce}"));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("commandQueue");
        let mut bytes = header(-123_456_789, 20, 20);
        bytes.extend([0; 8]);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(inspect(&path), Ok(false));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(root.join("commandQueue.new"), b"incomplete replacement").unwrap();
        assert_eq!(inspect(&path), Err(HandoverError::Incomplete));
        std::fs::remove_dir_all(root).unwrap();
    }
}
