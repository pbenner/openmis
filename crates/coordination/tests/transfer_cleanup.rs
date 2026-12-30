//! Physical process/database fencing; synthetic isolated metadata and private roots.
#[path = "support/generation.rs"]
#[allow(
    dead_code,
    reason = "Shared physical generation fixture also supports coordinator recovery."
)]
mod generation;
#[path = "support/process_fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared physical fixture also exposes direct engine assertions."
)]
mod process_fixture;
use generation::Generation;
use openmis_coordination::{
    decision::DecisionInput,
    operation::{AdmissionEvidence, OperationLimits, OperationRequest, Outcome, RequestIdentity},
    storage_participant::{StagedFile, StorageChange, StorageError, StorageParticipant},
    transfers::{ChunkReceipt, Create, Owner},
};
use openmis_domain::transfer::{FileInput, Limits, Manifest};
use serde_json::json;
use std::{collections::BTreeMap, fs, io::Cursor};
struct PauseCleanup {
    entered: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}
impl openmis_coordination::storage_participant::StorageObserver for PauseCleanup {
    fn reached(
        &self,
        point: openmis_coordination::storage_participant::StoragePoint,
    ) -> Result<(), StorageError> {
        if point == openmis_coordination::storage_participant::StoragePoint::ArtifactRemoved {
            if let Some(entered) = self.entered.lock().unwrap().take() {
                let _ = entered.send(());
            }
            self.release.lock().unwrap().recv().unwrap();
            return Err(StorageError::Interrupted);
        }
        Ok(())
    }
}

async fn chunk(
    g: &Generation,
    driver: &StorageParticipant,
    name: &str,
    expire: bool,
) -> StagedFile {
    let image = driver.stage(Cursor::new(b"chunk".to_vec())).await.unwrap();
    let reference = image.reference().unwrap();
    let manifest = Manifest::build(
        vec![FileInput {
            file_key: "file".into(),
            logical_path: "file".into(),
            size_bytes: 5,
        }],
        Limits {
            max_files: 1,
            max_total_bytes: 5,
            max_manifest_bytes: 1024,
        },
    )
    .unwrap();
    let transfer = g
        .store
        .create_transfer(Create {
            principal: "alice",
            key: name,
            identity: &json!({"fixture":name}),
            manifest: &manifest,
            owner: &Owner {
                kind: "objects".into(),
                id: "owner".into(),
            },
            resource: "storage-main",
            now: 1000,
            lifetime_seconds: 100,
            epoch: 1,
            max_pending: 10,
        })
        .await
        .unwrap();
    g.store
        .record_transfer_chunk(ChunkReceipt {
            actor: "alice",
            id: &transfer.id,
            revision: &transfer.manifest_revision,
            index: 0,
            sha256: &reference.sha256,
            staging_token: &reference.token,
            now: 1001,
            epoch: 1,
        })
        .await
        .unwrap();
    if expire {
        g.store
            .expire_transfer("alice", &transfer.id, 1, 1100)
            .await
            .unwrap();
    }
    reference
}
#[tokio::test]
async fn only_verified_fenced_cleanup_reclaims_orphans_and_terminal_chunks() {
    let g = Generation::create().await;
    let old = StorageParticipant::open(g.store.clone(), g.storage(1), None)
        .await
        .unwrap();
    let keep = chunk(&g, &old, "keep-upload-request", false).await;
    let expired = chunk(&g, &old, "expired-upload-request", true).await;
    let orphan = old.stage(Cursor::new(b"orphan".to_vec())).await.unwrap();
    let orphan_ref = orphan.reference().unwrap();
    let tree = old
        .stage_tree(BTreeMap::from([("nested/file".into(), orphan)]), 16, 65536)
        .await
        .unwrap();
    drop(tree);
    let claimed = old
        .stage(Cursor::new(b"commit decided".to_vec()))
        .await
        .unwrap();
    let claimed_ref = claimed.reference().unwrap();
    let evidence = old
        .admission(vec![StorageChange::Put {
            path: "new-file".into(),
            expected: None,
            content: claimed,
        }])
        .await
        .unwrap();
    let admission = g
        .store
        .admit_operation(
            OperationRequest {
                principal: "alice".into(),
                idempotency_key: "claimed-cleanup-request".into(),
                identity: RequestIdentity {
                    operation_id: "fixture-write".into(),
                    target: "file".into(),
                    payload: json!({}),
                    preconditions: BTreeMap::new(),
                },
            },
            1,
            OperationLimits {
                max_pending: 8,
                max_request_bytes: 65536,
                max_targets: 8,
            },
            || async {
                Ok(AdmissionEvidence {
                    participants: vec![evidence],
                    allocated_ids: vec![],
                    targets: vec!["file".into()],
                })
            },
        )
        .await
        .unwrap();
    let id = admission.operation.id;
    let ticket = g.store.participants(&id, 1).await.unwrap().pop().unwrap();
    old.prepare(&ticket).await.unwrap();
    g.store
        .record_decision(
            &id,
            1,
            DecisionInput {
                outcome: Outcome::Commit,
                result_body: Some(json!({"kind":"fixture","value":{"id":"file"}}).to_string()),
                result_identity: Some(json!({"kind":"fixture","id":"file"})),
                error_code: None,
                max_result_bytes: 65536,
            },
        )
        .await
        .unwrap();
    fs::write(
        g.roots.staging.join("operator-notes"),
        b"keep unknown names",
    )
    .unwrap();
    assert!(matches!(
        old.cleanup_staging(None, 1, 16).await,
        Err(StorageError::StaleOwner)
    ));
    g.fence().await;
    assert!(matches!(
        old.cleanup_staging(None, 1, 16).await,
        Err(StorageError::StaleOwner)
    ));
    let driver = StorageParticipant::open(g.store.clone(), g.storage(2), None)
        .await
        .unwrap();
    let mut cursor = None;
    let mut removed = 0;
    let mut retained = 0;
    loop {
        let page = driver.cleanup_staging(cursor, 1, 16).await.unwrap();
        assert!(page.examined <= 1);
        removed += page.removed;
        retained += page.retained;
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(removed, 3); // terminal chunk, unclaimed source, abandoned tree
    assert_eq!(retained, 3); // live chunk, immutable publication claim, unknown name
    assert!(g.roots.staging.join(&keep.token).is_file());
    assert!(g.roots.staging.join(&claimed_ref.token).is_file());
    assert!(!g.roots.staging.join(&expired.token).exists());
    assert!(!g.roots.staging.join(&orphan_ref.token).exists());
    assert_eq!(
        fs::read(g.roots.native.join("existing")).unwrap(),
        b"original"
    );
    assert!(!g.roots.native.join("new-file").exists());
    let mut admin = g.control_connection().await;
    let state: String = sqlx::query_scalar("SELECT state FROM openmis_control.participant WHERE operation_id=$1 AND resource='storage-main'")
        .bind(&id).fetch_one(&mut admin).await.unwrap();
    assert_eq!(state, "prepared");
    assert_eq!(
        g.store
            .operation_for("alice", &id)
            .await
            .unwrap()
            .unwrap()
            .decision,
        Some(Outcome::Commit)
    );
    let again = driver.cleanup_staging(None, 256, 16).await.unwrap();
    assert_eq!(again.removed, 0);
    // A symlink named like a token cannot redirect deletion outside staging.
    std::os::unix::fs::symlink(
        g.roots.native.join("existing"),
        g.roots.staging.join("00000000-0000-0000-0000-000000000001"),
    )
    .unwrap();
    assert!(matches!(
        driver.cleanup_staging(None, 256, 16).await,
        Err(StorageError::UnsafePath)
    ));
    assert_eq!(
        fs::read(g.roots.native.join("existing")).unwrap(),
        b"original"
    );
    fs::rename(
        g.roots.staging.join("00000000-0000-0000-0000-000000000001"),
        g.roots.staging.join("retained-test-symlink"),
    )
    .unwrap();
    fs::write(
        g.roots.staging.join("00000000-0000-0000-0000-000000000002"),
        b"abandoned fixture bytes",
    )
    .unwrap();
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (release, receiver) = std::sync::mpsc::channel();
    let pausing = StorageParticipant::open(
        g.store.clone(),
        g.storage(2),
        Some(std::sync::Arc::new(PauseCleanup {
            entered: std::sync::Mutex::new(Some(entered)),
            release: std::sync::Mutex::new(receiver),
        })),
    )
    .await
    .unwrap();
    let pending = tokio::spawn(async move { pausing.cleanup_staging(None, 256, 16).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), waiting)
        .await
        .unwrap()
        .unwrap();
    pending.abort(); // disconnect must not release the blocking worker's locks
    sqlx::query("SET lock_timeout='100ms'")
        .execute(&mut admin)
        .await
        .unwrap();
    assert!(
        sqlx::query("UPDATE openmis_control.installation SET mode='enabled' WHERE singleton")
            .execute(&mut admin)
            .await
            .is_err()
    );
    release.send(()).unwrap();
    sqlx::query("SET lock_timeout='5s'")
        .execute(&mut admin)
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET mode='enabled' WHERE singleton")
        .execute(&mut admin)
        .await
        .unwrap();
    assert!(matches!(
        driver.cleanup_staging(None, 256, 16).await,
        Err(StorageError::StaleOwner)
    ));
    drop(admin);
    drop(driver);
    drop(old);
    g.close().await;
}
