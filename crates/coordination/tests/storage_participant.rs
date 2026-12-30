#[path = "storage_participant/assembled_tree.rs"]
mod assembled_tree;
#[path = "storage_participant/bootstrap.rs"]
mod bootstrap;
#[path = "storage_participant/cross_copy.rs"]
mod cross_copy;
#[path = "storage_participant/directory_times.rs"]
mod directory_times;
#[path = "storage_participant/identities.rs"]
mod identities;
#[path = "support/isolated.rs"]
mod isolated;
#[path = "storage_participant/ordered.rs"]
mod ordered;
#[path = "storage_participant/snapshots.rs"]
mod snapshots;
#[path = "storage_participant/staged_tree.rs"]
mod staged_tree;
#[path = "storage_participant/transfers.rs"]
mod transfers;
#[path = "storage_participant/uploads.rs"]
mod uploads;
use openmis_coordination::{
    control::ControlStore,
    decision::DecisionInput,
    operation::{AdmissionEvidence, OperationLimits, OperationRequest, Outcome, RequestIdentity},
    participant::ParticipantState,
    storage_participant::{
        StorageChange, StorageError, StorageObserver, StorageParticipant, StoragePoint,
        StorageSettings,
    },
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

fn settings(installation: &str) -> StorageSettings {
    let base = PathBuf::from(
        std::env::var("OPENMIS_STORAGE_TEST_ROOT")
            .expect("Explicit isolated storage output root required"),
    );
    assert!(base.is_absolute());
    fs::create_dir_all(&base).unwrap();
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = base.join(unique.to_string());
    fs::create_dir(&root).unwrap();
    for name in ["native", "state", "staging"] {
        let p = root.join(name);
        fs::create_dir(&p).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let owner = fs::metadata(&root).unwrap();
    StorageSettings {
        resource: "storage-main".into(),
        installation: installation.into(),
        epoch: 1,
        committed_root: root.join("native"),
        state_root: root.join("state"),
        staging_root: root.join("staging"),
        max_file_bytes: 1_048_576,
        max_changes: 32,
        max_concurrency: 4,
        owner_uid: owner.uid(),
        owner_gid: owner.gid(),
        new_file_mode: 0o640,
        new_directory_mode: 0o750,
    }
}
fn request() -> OperationRequest {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    OperationRequest {
        principal: "storage-fixture".into(),
        idempotency_key: format!("storage-request-{unique}"),
        identity: RequestIdentity {
            operation_id: "commit_transfer".into(),
            target: "file-fixture".into(),
            payload: json!({"fixture":unique.to_string()}),
            preconditions: BTreeMap::new(),
        },
    }
}
async fn admit(
    store: &ControlStore,
    driver: &StorageParticipant,
    changes: Vec<StorageChange>,
) -> String {
    let admission = driver.admission(changes).await.unwrap();
    store
        .admit_operation(
            request(),
            1,
            OperationLimits {
                max_pending: 64,
                max_request_bytes: 4096,
                max_targets: 64,
            },
            || async {
                Ok(AdmissionEvidence {
                    participants: vec![admission],
                    allocated_ids: vec!["fixture-file-version".into()],
                    targets: vec!["file-fixture".into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id
}
fn decision(outcome: Outcome) -> DecisionInput {
    DecisionInput {
        outcome,
        result_body: (outcome == Outcome::Commit)
            .then(|| json!({"kind":"file","value":{"id":"fixture-file-version"}}).to_string()),
        result_identity: (outcome == Outcome::Commit)
            .then(|| json!({"kind":"file","id":"fixture-file-version"})),
        error_code: (outcome == Outcome::Abort).then(|| "fixture_abort".into()),
        max_result_bytes: 4096,
    }
}

#[tokio::test]
async fn native_copy_staging_pins_exact_bytes_and_rejects_stale_or_non_file_inputs() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let bytes = b"native snapshot bytes\0\xff";
    fs::write(settings.committed_root.join("source ü"), bytes).unwrap();
    fs::create_dir(settings.committed_root.join("directory")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let version = storage.inspect("source ü").await.unwrap().unwrap();
    let image = storage.stage_copy("source ü", &version).await.unwrap();
    assert_eq!(
        fs::read(settings.committed_root.join("source ü")).unwrap(),
        bytes
    );
    assert!(!settings.committed_root.join("snapshot").exists());
    let operation = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "snapshot".into(),
            expected: None,
            content: image,
        }],
    )
    .await;
    let ticket = db
        .store
        .participants(&operation, 1)
        .await
        .unwrap()
        .pop()
        .unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&operation, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    assert_eq!(
        fs::read(settings.committed_root.join("snapshot")).unwrap(),
        bytes
    );
    fs::write(settings.committed_root.join("source ü"), b"replacement").unwrap();
    assert!(matches!(
        storage.stage_copy("source ü", &version).await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(
        fs::read(settings.committed_root.join("snapshot")).unwrap(),
        bytes
    );
    let directory = storage.inspect("directory").await.unwrap().unwrap();
    assert!(matches!(
        storage.stage_copy("directory", &directory).await,
        Err(StorageError::Invalid)
    ));
    assert!(matches!(
        storage.stage_copy("../escape", &version).await,
        Err(StorageError::UnsafePath)
    ));
    db.admin.close().await;
    db.store.close().await;
}
struct InterruptOnce {
    point: StoragePoint,
    hit: AtomicBool,
}
impl StorageObserver for InterruptOnce {
    fn reached(&self, point: StoragePoint) -> Result<(), StorageError> {
        if point == self.point && !self.hit.swap(true, Ordering::SeqCst) {
            Err(StorageError::Interrupted)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn durable_commit_replays_after_each_filesystem_boundary_without_repeating_effects() {
    for point in [
        StoragePoint::JournalPrepared,
        StoragePoint::BeforeImageMoved,
        StoragePoint::AfterImagePublished,
        StoragePoint::OutcomeRecorded,
    ] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        fs::write(settings.committed_root.join("existing"), b"original").unwrap();
        fs::create_dir(settings.committed_root.join("directory")).unwrap();
        fs::write(
            settings.committed_root.join("directory/child"),
            b"preserved",
        )
        .unwrap();
        fs::write(settings.committed_root.join("removed"), b"trash-original").unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let old = storage.inspect("existing").await.unwrap().unwrap();
        let directory = storage.inspect("directory").await.unwrap().unwrap();
        let removed = storage.inspect("removed").await.unwrap().unwrap();
        let staged = storage
            .stage(Cursor::new(b"replacement".to_vec()))
            .await
            .unwrap();
        let nested = storage
            .stage(Cursor::new(b"nested".to_vec()))
            .await
            .unwrap();
        let op = admit(
            &db.store,
            &storage,
            vec![
                StorageChange::Put {
                    path: "existing".into(),
                    expected: Some(old),
                    content: staged,
                },
                StorageChange::Move {
                    source: "directory".into(),
                    target: "renamed".into(),
                    expected: directory,
                },
                StorageChange::Remove {
                    path: "removed".into(),
                    expected: removed,
                },
                StorageChange::MakeDirectory {
                    path: "new-directory".into(),
                },
                StorageChange::Put {
                    path: "new-directory/nested".into(),
                    expected: None,
                    content: nested,
                },
            ],
        )
        .await;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        let interrupt = Arc::new(InterruptOnce {
            point,
            hit: AtomicBool::new(false),
        });
        let interrupted =
            StorageParticipant::open(db.store.clone(), settings.clone(), Some(interrupt.clone()))
                .await
                .unwrap();
        let prepared = interrupted.prepare(&ticket).await;
        if point == StoragePoint::JournalPrepared {
            assert_eq!(prepared, Err(StorageError::Interrupted));
            storage.prepare(&ticket).await.unwrap();
        } else {
            prepared.unwrap();
        }
        assert_eq!(
            fs::read(settings.committed_root.join("existing")).unwrap(),
            b"original"
        );
        assert!(settings.committed_root.join("directory/child").is_file());
        assert!(!settings.committed_root.join("new-directory").exists());
        let permit = db
            .store
            .record_decision(&op, 1, decision(Outcome::Commit))
            .await
            .unwrap();
        let resolved = interrupted.resolve(&permit, &ticket).await;
        if point == StoragePoint::JournalPrepared {
            resolved.unwrap();
        } else {
            assert_eq!(resolved, Err(StorageError::Interrupted));
        }
        let restarted = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let permit = db.store.decision_permit(&op, 1).await.unwrap().unwrap();
        restarted.resolve(&permit, &ticket).await.unwrap();
        restarted.resolve(&permit, &ticket).await.unwrap();
        assert!(interrupt.hit.load(Ordering::SeqCst));
        assert_eq!(
            fs::read(settings.committed_root.join("existing")).unwrap(),
            b"replacement"
        );
        assert_eq!(
            fs::read(settings.committed_root.join("renamed/child")).unwrap(),
            b"preserved"
        );
        assert_eq!(
            fs::read(settings.committed_root.join("new-directory/nested")).unwrap(),
            b"nested"
        );
        assert!(!settings.committed_root.join("removed").exists());
        assert_eq!(
            db.store.participants(&op, 1).await.unwrap()[0].state(),
            ParticipantState::Committed
        );
        assert_eq!(
            db.store
                .operation_for("storage-fixture", &op)
                .await
                .unwrap()
                .unwrap()
                .state,
            openmis_coordination::operation::OperationState::CommitDecided
        );
        db.admin.close().await;
        db.store.close().await;
    }
}
#[tokio::test]
async fn abort_cleans_owned_staging_and_keeps_native_paths_and_bytes() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::write(settings.committed_root.join("existing"), b"original").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let old = storage.inspect("existing").await.unwrap().unwrap();
    let staged = storage
        .stage(Cursor::new(b"must-not-publish".to_vec()))
        .await
        .unwrap();
    let op = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "existing".into(),
            expected: Some(old),
            content: staged,
        }],
    )
    .await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Abort))
        .await
        .unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    assert_eq!(
        fs::read(settings.committed_root.join("existing")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    assert_eq!(
        db.store.participants(&op, 1).await.unwrap()[0].state(),
        ParticipantState::Aborted
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn paths_layouts_capacity_and_stale_preconditions_fail_before_acceptance() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::write(settings.committed_root.join("original"), b"before").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let old = storage.inspect("original").await.unwrap().unwrap();
    let staged = storage.stage(Cursor::new(b"after".to_vec())).await.unwrap();
    for path in [
        "../escape",
        "/absolute",
        "a//b",
        "a/./b",
        "a\\b",
        "a/../b",
        "",
    ] {
        assert!(matches!(
            storage
                .admission(vec![StorageChange::Put {
                    path: path.into(),
                    expected: None,
                    content: staged.clone()
                }])
                .await,
            Err(StorageError::UnsafePath)
        ));
    }
    assert!(matches!(
        storage
            .admission(vec![StorageChange::Put {
                path: "missing/child".into(),
                expected: None,
                content: staged.clone()
            }])
            .await,
        Err(StorageError::Conflict)
    ));
    std::os::unix::fs::symlink(
        &settings.staging_root,
        settings.committed_root.join("escape"),
    )
    .unwrap();
    assert_eq!(
        storage.inspect("escape").await,
        Err(StorageError::UnsafePath)
    );
    assert!(matches!(
        storage
            .admission(vec![StorageChange::Put {
                path: "escape/child".into(),
                expected: None,
                content: staged.clone()
            }])
            .await,
        Err(StorageError::UnsafePath)
    ));
    fs::write(
        settings.committed_root.join("original"),
        b"changed-outside-generation",
    )
    .unwrap();
    assert!(matches!(
        storage
            .admission(vec![StorageChange::Put {
                path: "original".into(),
                expected: Some(old),
                content: staged
            }])
            .await,
        Err(StorageError::Conflict)
    ));
    fs::hard_link(
        settings.committed_root.join("original"),
        settings.committed_root.join("alias"),
    )
    .unwrap();
    assert_eq!(
        storage.inspect("alias").await,
        Err(StorageError::UnsupportedLayout)
    );
    let count = fs::read_dir(&settings.staging_root).unwrap().count();
    assert!(matches!(
        storage
            .stage(Cursor::new(vec![0; settings.max_file_bytes as usize + 1]))
            .await,
        Err(StorageError::Capacity)
    ));
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), count);
    let mut bad = settings.clone();
    bad.state_root = bad.committed_root.clone();
    assert!(matches!(
        StorageParticipant::open(db.store.clone(), bad, None).await,
        Err(StorageError::UnsafePath)
    ));
    let mut alias = settings.clone();
    alias.resource = "alternate-name".into();
    assert!(matches!(
        StorageParticipant::open(db.store.clone(), alias, None).await,
        Err(StorageError::Conflict)
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.operation")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 0);
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn claims_serialize_parent_changes_allow_siblings_and_prevent_payload_reuse() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("parent")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let staged = storage.stage(Cursor::new(b"first".to_vec())).await.unwrap();
    let first = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "parent/first".into(),
            expected: None,
            content: staged.clone(),
        }],
    )
    .await;
    let parent = storage.inspect("parent").await.unwrap().unwrap();
    let other = storage
        .stage(Cursor::new(b"second".to_vec()))
        .await
        .unwrap();
    let sibling = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "parent/second".into(),
            expected: None,
            content: other.clone(),
        }],
    )
    .await;
    for change in [
        StorageChange::Remove {
            path: "parent".into(),
            expected: parent,
        },
        StorageChange::Put {
            path: "parent/first".into(),
            expected: None,
            content: other,
        },
        StorageChange::Put {
            path: "unrelated".into(),
            expected: None,
            content: staged,
        },
    ] {
        let admission = storage.admission(vec![change]).await.unwrap();
        let result = db
            .store
            .admit_operation(
                request(),
                1,
                OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 4096,
                    max_targets: 64,
                },
                || async {
                    Ok(AdmissionEvidence {
                        participants: vec![admission],
                        allocated_ids: vec![],
                        targets: vec!["fixture-file".into()],
                    })
                },
            )
            .await;
        assert!(matches!(
            result,
            Err(openmis_coordination::operation::OperationError::Conflict)
        ));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.operation")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 2);
    for id in [first, sibling] {
        let ticket = db.store.participants(&id, 1).await.unwrap().pop().unwrap();
        // ABORT is valid before filesystem preparation and must clean its payload.
        let permit = db
            .store
            .record_decision(&id, 1, decision(Outcome::Abort))
            .await
            .unwrap();
        storage.resolve(&permit, &ticket).await.unwrap();
    }
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn descriptor_leases_cover_admission_and_block_only_conflicting_paths() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("parent")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let staged = storage
        .stage(Cursor::new(b"content".to_vec()))
        .await
        .unwrap();
    let first = storage
        .admission(vec![StorageChange::Put {
            path: "parent/first".into(),
            expected: None,
            content: staged.clone(),
        }])
        .await
        .unwrap();
    let peer = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    assert!(matches!(
        peer.admission(vec![StorageChange::Put {
            path: "parent/first".into(),
            expected: None,
            content: staged.clone()
        }])
        .await,
        Err(StorageError::Busy)
    ));
    let sibling = peer
        .admission(vec![StorageChange::Put {
            path: "parent/second".into(),
            expected: None,
            content: staged.clone(),
        }])
        .await
        .unwrap();
    drop(sibling);
    drop(first);
    let released = peer
        .admission(vec![StorageChange::Put {
            path: "parent/first".into(),
            expected: None,
            content: staged,
        }])
        .await
        .unwrap();
    drop(released);
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn unknown_storage_outcome_preserves_the_commit_and_native_before_image() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::write(settings.committed_root.join("existing"), b"original").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let staged = storage
        .stage(Cursor::new(b"replacement".to_vec()))
        .await
        .unwrap();
    let old = storage.inspect("existing").await.unwrap().unwrap();
    let op = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "existing".into(),
            expected: Some(old),
            content: staged,
        }],
    )
    .await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    let payload = fs::read_dir(&settings.staging_root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::remove_file(payload).unwrap();
    assert_eq!(
        storage.resolve(&permit, &ticket).await,
        Err(StorageError::IntegrityIncident)
    );
    assert_eq!(
        fs::read(settings.committed_root.join("existing")).unwrap(),
        b"original"
    );
    assert_eq!(
        db.store.decision(&op).await.unwrap().unwrap().outcome,
        Outcome::Commit
    );
    assert_eq!(
        db.store.participants(&op, 1).await.unwrap()[0].state(),
        ParticipantState::Prepared
    );
    assert!(
        db.store
            .record_decision(&op, 1, decision(Outcome::Abort))
            .await
            .is_err()
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn a_blocked_or_stale_owner_cannot_prepare_stage_or_publish() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let staged = storage
        .stage(Cursor::new(b"content".to_vec()))
        .await
        .unwrap();
    let op = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "new".into(),
            expected: None,
            content: staged,
        }],
    )
    .await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET mode='blocked' WHERE singleton")
        .execute(&db.admin)
        .await
        .unwrap();
    assert_eq!(
        storage.prepare(&ticket).await,
        Err(StorageError::StaleOwner)
    );
    assert!(matches!(
        storage.stage(Cursor::new(b"forbidden".to_vec())).await,
        Err(StorageError::StaleOwner)
    ));
    assert_eq!(
        storage.resolve(&permit, &ticket).await,
        Err(StorageError::StaleOwner)
    );
    assert!(db.store.decision_permit(&op, 1).await.is_err());
    assert!(!settings.committed_root.join("new").exists());
    let mut stale = settings.clone();
    stale.epoch = 2;
    assert!(matches!(
        StorageParticipant::open(db.store.clone(), stale, None).await,
        Err(StorageError::StaleOwner)
    ));
    db.admin.close().await;
    db.store.close().await;
}

struct PauseOnce {
    entered: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

struct BrokenReader;
impl std::io::Read for BrokenReader {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("fixture interrupted stream"))
    }
}
#[tokio::test]
async fn failed_streams_leave_no_partial_payload_and_extended_metadata_is_not_lost() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    assert!(matches!(
        storage.stage(BrokenReader).await,
        Err(StorageError::Unavailable)
    ));
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    let file = fs::File::create(settings.committed_root.join("extended")).unwrap();
    rustix::fs::fsetxattr(
        &file,
        "user.fixture",
        b"must-preserve",
        rustix::fs::XattrFlags::CREATE,
    )
    .unwrap();
    assert_eq!(
        storage.inspect("extended").await,
        Err(StorageError::UnsupportedLayout)
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn abort_cleanup_replays_after_removing_only_part_of_the_payloads() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let first = storage.stage(Cursor::new(b"first".to_vec())).await.unwrap();
    let second = storage
        .stage(Cursor::new(b"second".to_vec()))
        .await
        .unwrap();
    let op = admit(
        &db.store,
        &storage,
        vec![
            StorageChange::Put {
                path: "first".into(),
                expected: None,
                content: first,
            },
            StorageChange::Put {
                path: "second".into(),
                expected: None,
                content: second,
            },
        ],
    )
    .await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Abort))
        .await
        .unwrap();
    let interrupted = StorageParticipant::open(
        db.store.clone(),
        settings.clone(),
        Some(Arc::new(InterruptOnce {
            point: StoragePoint::ArtifactRemoved,
            hit: AtomicBool::new(false),
        })),
    )
    .await
    .unwrap();
    assert_eq!(
        interrupted.resolve(&permit, &ticket).await,
        Err(StorageError::Interrupted)
    );
    let remaining = fs::read_dir(&settings.staging_root)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_type().unwrap().is_file())
        .count();
    assert_eq!(remaining, 1);
    storage.resolve(&permit, &ticket).await.unwrap();
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&settings.committed_root).unwrap().count(), 0);
    db.admin.close().await;
    db.store.close().await;
}
impl StorageObserver for PauseOnce {
    fn reached(&self, point: StoragePoint) -> Result<(), StorageError> {
        if point == StoragePoint::AfterImagePublished
            && let Some(sender) = self.entered.lock().unwrap().take()
        {
            sender.send(()).unwrap();
            self.release
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .map_err(|_| StorageError::Interrupted)?;
        }
        Ok(())
    }
}
#[tokio::test]
async fn caller_cancellation_keeps_the_blocking_filesystem_lease_until_work_finishes() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let staged = storage
        .stage(Cursor::new(b"content".to_vec()))
        .await
        .unwrap();
    let op = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "new".into(),
            expected: None,
            content: staged,
        }],
    )
    .await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let observer = Arc::new(PauseOnce {
        entered: std::sync::Mutex::new(Some(entered)),
        release: std::sync::Mutex::new(wait),
    });
    let mut bounded = settings.clone();
    bounded.max_concurrency = 1;
    let paused = StorageParticipant::open(db.store.clone(), bounded, Some(observer))
        .await
        .unwrap();
    let worker = paused.clone();
    let work_ticket = ticket.clone();
    let task = tokio::spawn(async move { worker.resolve(&permit, &work_ticket).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), ready)
        .await
        .unwrap()
        .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let permit = db.store.decision_permit(&op, 1).await.unwrap().unwrap();
    assert_eq!(paused.inspect("new").await, Err(StorageError::Busy));
    assert_eq!(
        storage.resolve(&permit, &ticket).await,
        Err(StorageError::Busy)
    );
    release.send(()).unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match storage.resolve(&permit, &ticket).await {
            Ok(()) => break,
            Err(StorageError::Busy) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await
            }
            error => panic!("Unexpected replay result: {error:?}"),
        }
    }
    assert_eq!(
        fs::read(settings.committed_root.join("new")).unwrap(),
        b"content"
    );
    db.admin.close().await;
    db.store.close().await;
}
