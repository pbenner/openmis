//! Verified private staging only; native publication remains a separate decision.
use super::*;
use openmis_coordination::storage_participant::{StagedFile, StorageParticipant};
use sha2::{Digest, Sha256};
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
#[tokio::test]
async fn staged_chunks_reject_short_oversized_and_changed_bytes_before_acceptance() {
    let f = isolated::create().await;
    let settings = settings(&f.installation);
    let participant = StorageParticipant::open(f.store, settings.clone(), None)
        .await
        .unwrap();
    let original = b"chunk bytes";
    for (bytes, size, digest) in [
        (original.as_slice(), 20, hash(original)),
        (original.as_slice(), 4, hash(original)),
        (original.as_slice(), 11, hash(b"different")),
    ] {
        assert!(
            participant
                .stage_verified(Cursor::new(bytes.to_vec()), size, &digest)
                .await
                .is_err()
        );
        assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&settings.committed_root).unwrap().count(), 0);
    }
    let staged = participant
        .stage_verified(
            Cursor::new(original.to_vec()),
            original.len() as u64,
            &hash(original),
        )
        .await
        .unwrap();
    let reference = staged.reference().unwrap();
    assert_eq!(reference.size_bytes, 11);
    assert_eq!(reference.sha256, hash(original));
    participant.verify_staged(&reference).await.unwrap();
    let mut traversal = reference.clone();
    traversal.token = "../escape".into();
    assert_eq!(
        participant.verify_staged(&traversal).await.unwrap_err(),
        StorageError::Invalid
    );
    fs::write(settings.staging_root.join(&reference.token), b"wrong bytes").unwrap();
    assert!(participant.verify_staged(&reference).await.is_err());
    assert_eq!(fs::read_dir(&settings.committed_root).unwrap().count(), 0);
}
#[tokio::test]
async fn verified_parts_assemble_in_order_and_keep_source_artifacts_unchanged() {
    let f = isolated::create().await;
    let settings = settings(&f.installation);
    let participant = StorageParticipant::open(f.store, settings.clone(), None)
        .await
        .unwrap();
    let mut refs = Vec::new();
    for bytes in [b"first".as_slice(), b"".as_slice(), b"last".as_slice()] {
        refs.push(
            participant
                .stage_verified(
                    Cursor::new(bytes.to_vec()),
                    bytes.len() as u64,
                    &hash(bytes),
                )
                .await
                .unwrap()
                .reference()
                .unwrap(),
        );
    }
    let stream = refs.clone().into_iter().map(Ok::<StagedFile, StorageError>);
    let joined = participant
        .stage_parts(stream, 9, &hash(b"firstlast"))
        .await
        .unwrap();
    assert_eq!(
        fs::read(
            settings
                .staging_root
                .join(&joined.reference().unwrap().token)
        )
        .unwrap(),
        b"firstlast"
    );
    for part in &refs {
        participant.verify_staged(part).await.unwrap();
    }
    let mut reversed = refs.clone();
    reversed.reverse();
    assert!(
        participant
            .stage_parts(reversed.into_iter().map(Ok), 9, &hash(b"firstlast"))
            .await
            .is_err()
    );
    let mut wrong = refs.clone();
    wrong[0].sha256 = hash(b"wrong");
    assert!(
        participant
            .stage_parts(wrong.into_iter().map(Ok), 9, &hash(b"firstlast"))
            .await
            .is_err()
    );
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 4);
    assert_eq!(fs::read_dir(&settings.committed_root).unwrap().count(), 0);
}
