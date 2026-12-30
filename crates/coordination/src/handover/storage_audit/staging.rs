//! Accepted chunks of terminal transfers are retained receipts, not live work.
//! Missing chunks may have been reclaimed; every retained byte must still match.
use super::{Directory, HandoverError, Kind, names, unavailable};
use openmis_domain::transfer::CHUNK_BYTES;
use sqlx::{PgConnection, Row};
use std::collections::BTreeMap;

pub(super) struct Chunk {
    size: u64,
    sha256: String,
}
pub(super) async fn accepted(
    connection: &mut PgConnection,
    resource: &str,
) -> Result<BTreeMap<String, Chunk>, HandoverError> {
    let (count, bytes): (i64, i64) = sqlx::query_as("SELECT count(*),coalesce(sum(octet_length(t.manifest::text)+octet_length(c.staging_token)+128),0)::bigint FROM openmis_control.transfer_chunk c JOIN openmis_control.transfer t ON t.id=c.transfer_id WHERE t.resource=$1 AND t.state IN ('committed','cancelled','expired','failed')")
        .bind(resource).fetch_one(&mut *connection).await.map_err(unavailable)?;
    if count > 100_000 || bytes > 67_108_864 {
        return Err(HandoverError::Incomplete);
    }
    let rows = sqlx::query("SELECT c.chunk_index,c.staging_token,c.sha256,t.manifest FROM openmis_control.transfer_chunk c JOIN openmis_control.transfer t ON t.id=c.transfer_id WHERE t.resource=$1 AND t.state IN ('committed','cancelled','expired','failed') ORDER BY t.id,c.chunk_index")
        .bind(resource).fetch_all(&mut *connection).await.map_err(unavailable)?;
    let mut chunks = BTreeMap::new();
    for row in rows {
        let manifest = crate::transfers::decode_manifest(row.get("manifest"))
            .map_err(|_| HandoverError::Incomplete)?;
        let index = u64::try_from(row.get::<i64, _>("chunk_index"))
            .map_err(|_| HandoverError::Incomplete)?;
        let expected = manifest
            .chunk(index)
            .map_err(|_| HandoverError::Incomplete)?;
        let token: String = row.get("staging_token");
        if token.len() != 36
            || !token.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
                }
            })
            || chunks
                .insert(
                    token,
                    Chunk {
                        size: expected.size_bytes,
                        sha256: row.get("sha256"),
                    },
                )
                .is_some()
        {
            return Err(HandoverError::Incomplete);
        }
    }
    Ok(chunks)
}
pub(super) fn inspect(
    staging: &Directory,
    backups: &BTreeMap<String, ()>,
    chunks: &BTreeMap<String, Chunk>,
) -> Result<(), HandoverError> {
    for name in names(staging)? {
        if backups.contains_key(&name) {
            continue;
        }
        let chunk = chunks.get(&name).ok_or(HandoverError::Incomplete)?;
        let observed = staging
            .version(&name, true, CHUNK_BYTES)
            .map_err(|_| HandoverError::Incomplete)?
            .ok_or(HandoverError::Incomplete)?;
        if observed.kind != Kind::File
            || observed.size != chunk.size
            || observed.digest.as_deref() != Some(&chunk.sha256)
        {
            return Err(HandoverError::Incomplete);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        os::unix::fs::symlink,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn terminal_chunk_audit_rejects_changed_unknown_and_redirected_bytes() {
        let path = std::env::temp_dir().join(format!(
            "openmis-staging-audit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        let root = Directory::open_read_root(&path).unwrap();
        let name = "12345678-1234-1234-1234-123456789abc";
        let chunks = BTreeMap::from([(
            name.into(),
            Chunk {
                size: 8,
                sha256: format!("{:x}", Sha256::digest(b"accepted")),
            },
        )]);
        let backups = BTreeMap::new();
        assert!(inspect(&root, &backups, &chunks).is_ok());
        fs::write(path.join(name), b"accepted").unwrap();
        assert!(inspect(&root, &backups, &chunks).is_ok());
        fs::write(path.join(name), b"modified").unwrap();
        assert!(inspect(&root, &backups, &chunks).is_err());
        fs::write(path.join(name), b"accepted").unwrap();
        fs::write(path.join("unknown"), b"unclaimed").unwrap();
        assert!(inspect(&root, &backups, &chunks).is_err());
        fs::remove_file(path.join("unknown")).unwrap();
        fs::remove_file(path.join(name)).unwrap();
        let outside = path.with_extension("outside");
        fs::write(&outside, b"accepted").unwrap();
        symlink(&outside, path.join(name)).unwrap();
        assert!(inspect(&root, &backups, &chunks).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"accepted");
        fs::remove_file(path.join(name)).unwrap();
        fs::remove_file(outside).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
