use super::*;
use sha2::{Digest, Sha256};

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[tokio::test]
async fn assembled_tree_consumes_only_private_assembly_copies_and_retains_chunks() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    fs::write(settings.committed_root.join("unrelated"), b"native").unwrap();
    let chunk = storage
        .stage_verified(Cursor::new(b"123456789"), 9, &hash(b"123456789"))
        .await
        .unwrap()
        .reference()
        .unwrap();
    let content = storage
        .assemble_parts(vec![Ok(chunk.clone())].into_iter(), 9, &chunk.sha256)
        .await
        .unwrap();
    let input = content.reference().unwrap();
    let empty = storage
        .assemble_parts(std::iter::empty(), 0, &hash(b""))
        .await
        .unwrap();
    let empty_input = empty.reference().unwrap();
    let tree = storage
        .stage_assembled_tree(
            BTreeMap::from([
                ("original/payload/測定.bin".into(), content),
                ("original/payload/empty".into(), empty),
            ]),
            32,
            65536,
        )
        .await
        .unwrap();
    assert_eq!(
        tree.entries()["original/payload/測定.bin"].sha256.as_ref(),
        Some(&chunk.sha256)
    );
    assert_eq!(
        tree.entries()["original/payload/測定.bin"].crc32,
        Some(-873187034)
    );
    assert_eq!(tree.entries()["original/payload/empty"].size_bytes, 0);
    assert!(!settings.staging_root.join(input.token).exists());
    assert!(!settings.staging_root.join(empty_input.token).exists());
    storage.verify_staged(&chunk).await.unwrap();
    assert_eq!(
        fs::read(settings.committed_root.join("unrelated")).unwrap(),
        b"native"
    );
    let entries = fs::read_dir(&settings.staging_root)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        entries.len(),
        2,
        "Only the accepted chunk and complete tree remain"
    );
}

#[tokio::test]
async fn failed_assembled_tree_does_not_consume_changed_input_or_accepted_chunks() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let chunk = storage
        .stage_verified(Cursor::new(b"original"), 8, &hash(b"original"))
        .await
        .unwrap()
        .reference()
        .unwrap();
    let content = storage
        .assemble_parts(vec![Ok(chunk.clone())].into_iter(), 8, &chunk.sha256)
        .await
        .unwrap();
    let input = content.reference().unwrap();
    fs::write(settings.staging_root.join(&input.token), b"modified").unwrap();
    assert!(
        storage
            .stage_assembled_tree(BTreeMap::from([("file".into(), content)]), 32, 65536)
            .await
            .is_err()
    );
    assert_eq!(
        fs::read(settings.staging_root.join(input.token)).unwrap(),
        b"modified"
    );
    storage.verify_staged(&chunk).await.unwrap();
    assert_eq!(fs::read_dir(&settings.committed_root).unwrap().count(), 0);
}
