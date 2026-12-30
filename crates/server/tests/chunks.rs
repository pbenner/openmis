//! Real private filesystem bytes with controlled native authorization. Publication
//! and native registration are deliberately outside this transfer-service harness.
#[path = "chunks/fixture.rs"]
mod chunks;
#[path = "../../coordination/tests/support/isolated.rs"]
#[allow(
    dead_code,
    reason = "Shared fixture exposes administrative observations."
)]
mod isolated;
use chunks::*;
use openmis_coordination::transfers::Error;
use openmis_domain::transfer::State;
use std::{collections::BTreeMap, io::Cursor, sync::atomic::Ordering};

#[tokio::test]
async fn read_visibility_survives_write_revocation_but_staging_rechecks_write_grants() {
    let f = fixture().await;
    let t = f.create().await;
    f.chunks
        .put(
            "alice",
            &t.id,
            &header(&t, 1),
            Pattern::new(8_388_608, 17, f.buffer.clone()),
        )
        .await
        .unwrap();
    f.writable.store(false, Ordering::SeqCst);
    assert_eq!(
        f.transfers
            .get("alice", &t.id, 1001)
            .await
            .unwrap()
            .received_chunks,
        1
    );
    assert_eq!(
        f.chunks
            .list("alice", &t.id, None, 10)
            .await
            .unwrap()
            .chunks
            .len(),
        1
    );
    let before = std::fs::read_dir(&f.staging).unwrap().count();
    assert!(matches!(
        f.chunks
            .put(
                "alice",
                &t.id,
                &header(&t, 1),
                Cursor::new(Vec::<u8>::new())
            )
            .await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        f.chunks
            .verify("alice", &t.id, &t.manifest_revision, &checksums())
            .await,
        Err(Error::NotFound)
    ));
    assert_eq!(std::fs::read_dir(&f.staging).unwrap().count(), before);
    // Revoke only write access during reception: read access remains, but no
    // durable chunk receipt may be accepted after the write grant disappears.
    f.writable.store(true, Ordering::SeqCst);
    let reader = Pattern::new(0, 8_388_608, f.buffer.clone()).revoke(f.writable.clone());
    assert!(matches!(
        f.chunks.put("alice", &t.id, &header(&t, 0), reader).await,
        Err(Error::NotFound)
    ));
    assert_eq!(
        f.transfers
            .get("alice", &t.id, 1001)
            .await
            .unwrap()
            .received_chunks,
        1
    );
    f.access.store(false, Ordering::SeqCst);
    assert!(matches!(
        f.chunks.list("alice", &t.id, None, 10).await,
        Err(Error::NotFound)
    ));
}

#[tokio::test]
async fn bounded_streaming_resumes_without_duplicate_receipts_and_verifies_complete_files() {
    let f = fixture().await;
    let t = f.create().await;
    let first = header(&t, 0);
    f.chunks
        .put(
            "alice",
            &t.id,
            &first,
            Pattern::new(0, 8_388_608, f.buffer.clone()),
        )
        .await
        .unwrap();
    let before = std::fs::read_dir(&f.staging).unwrap().count();
    let receipt = f
        .chunks
        .put(
            "alice",
            &t.id,
            &first,
            Pattern::new(0, 8_388_608, f.buffer.clone()),
        )
        .await
        .unwrap();
    assert_eq!(receipt.chunk.index, 0);
    assert_eq!(std::fs::read_dir(&f.staging).unwrap().count(), before);
    let mut conflicting = first.clone();
    conflicting.sha256 = "a".repeat(64);
    assert!(matches!(
        f.chunks
            .put("alice", &t.id, &conflicting, Cursor::new(Vec::<u8>::new()))
            .await,
        Err(Error::Conflict)
    ));
    let hashes = checksums();
    assert!(matches!(
        f.chunks
            .verify("alice", &t.id, &t.manifest_revision, &hashes)
            .await,
        Err(Error::Precondition)
    ));
    f.chunks
        .put(
            "alice",
            &t.id,
            &header(&t, 1),
            Pattern::new(8_388_608, 17, f.buffer.clone()),
        )
        .await
        .unwrap();
    let first_page = f.chunks.list("alice", &t.id, None, 1).await.unwrap();
    assert!(first_page.has_more);
    assert_eq!(first_page.chunks[0].chunk.index, 0);
    let last_page = f.chunks.list("alice", &t.id, Some(0), 1).await.unwrap();
    assert!(!last_page.has_more);
    assert_eq!(last_page.chunks[0].chunk.index, 1);
    assert!(matches!(
        f.chunks.list("bob", &t.id, None, 1).await,
        Err(Error::NotFound)
    ));
    let finished = f
        .chunks
        .verify("alice", &t.id, &t.manifest_revision, &hashes)
        .await
        .unwrap();
    assert_eq!(finished.transfer.state, State::Staged);
    assert_eq!(finished.files.len(), 2);
    assert_eq!(finished.files["empty"].reference().unwrap().size_bytes, 0);
    let bytes = std::fs::read(
        f.staging
            .join(&finished.files["data"].reference().unwrap().token),
    )
    .unwrap();
    assert_eq!(bytes.len(), 8_388_625);
    for (i, b) in bytes.iter().enumerate() {
        assert_eq!(*b, (i % 251) as u8);
    }
    assert!(f.buffer.load(Ordering::SeqCst) <= 65_536);
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        2
    );
    assert_eq!(std::fs::read_dir(&f.native).unwrap().count(), 0);
    let mut wrong = hashes.clone();
    wrong.insert("data".into(), "f".repeat(64));
    assert!(matches!(
        f.chunks
            .verify("alice", &t.id, &t.manifest_revision, &wrong)
            .await,
        Err(Error::Conflict)
    ));
}
#[tokio::test]
async fn invalid_chunks_ownership_and_expiry_never_record_accepted_bytes() {
    let f = fixture().await;
    let t = f.create().await;
    let valid = header(&t, 1);
    let mut invalid = Vec::new();
    for field in ["index", "file", "offset", "size", "total", "revision"] {
        let mut h = valid.clone();
        match field {
            "index" => h.index = 99,
            "file" => h.file_key = "wrong".into(),
            "offset" => h.file_offset_bytes = 0,
            "size" => h.size_bytes = 18,
            "total" => h.total_file_bytes = 1,
            _ => h.manifest_revision = "old".into(),
        };
        invalid.push(h);
    }
    for h in invalid {
        assert!(
            f.chunks
                .put("alice", &t.id, &h, Cursor::new(vec![1u8; 17]))
                .await
                .is_err()
        );
    }
    assert!(matches!(
        f.chunks
            .put("bob", &t.id, &valid, Cursor::new(vec![1u8; 17]))
            .await,
        Err(Error::NotFound)
    ));
    for bytes in [vec![1u8; 16], vec![1u8; 18], vec![1u8; 17]] {
        assert!(
            f.chunks
                .put("alice", &t.id, &valid, Cursor::new(bytes))
                .await
                .is_err()
        );
    }
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    f.now.store(1100, Ordering::SeqCst);
    assert!(matches!(
        f.chunks
            .put(
                "alice",
                &t.id,
                &valid,
                Pattern::new(8_388_608, 17, f.buffer.clone())
            )
            .await,
        Err(Error::Expired)
    ));
    f.settle().await;
    assert_eq!(std::fs::read_dir(&f.staging).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&f.native).unwrap().count(), 0);
    assert!(
        f.chunks
            .verify("alice", &t.id, &t.manifest_revision, &BTreeMap::new())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cancelled_streams_and_late_expiry_do_not_publish_progress() {
    let f = fixture_with_deadline(std::time::Duration::from_millis(250)).await;
    let t = f.create().await;
    assert!(matches!(
        f.chunks.put("alice", &t.id, &header(&t, 1), Never).await,
        Err(Error::Unavailable)
    ));
    f.settle().await;
    assert_eq!(std::fs::read_dir(&f.staging).unwrap().count(), 0);
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    let expired = Pattern::new(8_388_608, 17, f.buffer.clone()).expire(f.now.clone());
    assert!(matches!(
        f.chunks.put("alice", &t.id, &header(&t, 1), expired).await,
        Err(Error::Expired)
    ));
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    assert_eq!(std::fs::read_dir(&f.native).unwrap().count(), 0);
}
#[tokio::test]
async fn a_recorded_receipt_cannot_hide_missing_or_corrupted_staging_bytes() {
    let f = fixture().await;
    let t = f.create().await;
    let receipt = f
        .chunks
        .put(
            "alice",
            &t.id,
            &header(&t, 1),
            Pattern::new(8_388_608, 17, f.buffer.clone()),
        )
        .await
        .unwrap();
    std::fs::write(f.staging.join(receipt.staging_token), [0u8; 17]).unwrap();
    assert!(matches!(
        f.chunks
            .put(
                "alice",
                &t.id,
                &header(&t, 1),
                Pattern::new(8_388_608, 17, f.buffer.clone())
            )
            .await,
        Err(Error::Unavailable)
    ));
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        1
    );
    assert_eq!(std::fs::read_dir(&f.native).unwrap().count(), 0);
}

#[tokio::test]
async fn revoked_access_and_foreign_storage_cannot_accept_bytes() {
    use openmis_server::services::chunks::{ChunkServices, ChunkSettings};
    use std::{sync::Arc, time::Duration};
    let f = fixture().await;
    let other = fixture().await;
    let settings = ChunkSettings {
        max_concurrent: 1,
        max_verifications: 1,
        chunk_deadline: Duration::from_secs(10),
        verification_deadline: Duration::from_secs(10),
    };
    assert!(matches!(
        ChunkServices::new(
            f.transfers.clone(),
            vec![other.participant.clone()],
            settings,
            Arc::new(|| 1000)
        )
        .await,
        Err(Error::Invalid)
    ));
    assert!(matches!(
        ChunkServices::new(
            f.transfers.clone(),
            vec![f.participant.clone(), f.participant.clone()],
            settings,
            Arc::new(|| 1000)
        )
        .await,
        Err(Error::Invalid)
    ));
    let t = f.create().await;
    let reader = Pattern::new(8_388_608, 17, f.buffer.clone()).revoke(f.access.clone());
    assert!(matches!(
        f.chunks.put("alice", &t.id, &header(&t, 1), reader).await,
        Err(Error::NotFound)
    ));
    assert_eq!(
        f.store
            .transfer("alice", &t.id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    assert_eq!(std::fs::read_dir(&f.native).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&other.native).unwrap().count(), 0);
}
