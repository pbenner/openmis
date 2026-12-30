use super::*;
use std::sync::atomic::AtomicUsize;

struct InterruptNth {
    point: StoragePoint,
    target: usize,
    observed: AtomicUsize,
}
impl StorageObserver for InterruptNth {
    fn reached(&self, point: StoragePoint) -> Result<(), StorageError> {
        if point == self.point && self.observed.fetch_add(1, Ordering::SeqCst) + 1 == self.target {
            Err(StorageError::Interrupted)
        } else {
            Ok(())
        }
    }
}

#[tokio::test]
async fn ordered_new_owner_tree_commits_or_aborts_without_uncoordinated_directories() {
    for (outcome, point) in [
        (Outcome::Commit, StoragePoint::AfterImagePublished),
        (Outcome::Commit, StoragePoint::StepRecorded),
        (Outcome::Abort, StoragePoint::ArtifactRemoved),
    ] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        let root = &settings.committed_root;
        fs::create_dir(root.join("share ü")).unwrap();
        fs::write(root.join("share ü/unrelated"), b"preserved").unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let tree = storage
            .inspect_tree("share ü/new-store", 64, 65536)
            .await
            .unwrap();
        assert!(tree.entries().is_empty());
        let content = storage
            .stage(Cursor::new(b"first native bytes"))
            .await
            .unwrap();
        let admission = storage
            .admission_ordered(
                vec![tree],
                vec![
                    StorageChange::MakeDirectory {
                        path: "share ü/new-store".into(),
                    },
                    StorageChange::MakeDirectory {
                        path: "share ü/new-store/owner".into(),
                    },
                    StorageChange::Put {
                        path: "share ü/new-store/owner/file".into(),
                        expected: None,
                        content,
                    },
                ],
            )
            .await
            .unwrap();
        assert!(!root.join("share ü/new-store").exists());
        let op = db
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
                        targets: vec!["new-owner".into()],
                    })
                },
            )
            .await
            .unwrap()
            .operation
            .id;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        let projected = storage.admitted_projection(&ticket).await.unwrap();
        assert!(projected.before[0].entries().is_empty());
        assert_eq!(projected.after[0].entries().len(), 3);
        assert_eq!(projected.objects.len(), 3);
        assert!(!root.join("share ü/new-store").exists());
        storage.prepare(&ticket).await.unwrap();
        assert!(!root.join("share ü/new-store").exists());
        let permit = db
            .store
            .record_decision(&op, 1, decision(outcome))
            .await
            .unwrap();
        assert!(matches!(
            storage.admitted_projection(&ticket).await,
            Err(StorageError::Conflict)
        ));
        let interrupted = StorageParticipant::open(
            db.store.clone(),
            settings.clone(),
            Some(Arc::new(InterruptOnce {
                point,
                hit: AtomicBool::new(false),
            })),
        )
        .await
        .unwrap();
        assert_eq!(
            interrupted.resolve(&permit, &ticket).await,
            Err(StorageError::Interrupted)
        );
        storage.resolve(&permit, &ticket).await.unwrap();
        storage.resolve(&permit, &ticket).await.unwrap();
        if outcome == Outcome::Commit {
            for (path, expected) in &projected.objects {
                assert_eq!(
                    storage.inspect_object(path).await.unwrap().as_ref(),
                    Some(expected)
                );
            }
            assert_eq!(
                fs::read(root.join("share ü/new-store/owner/file")).unwrap(),
                b"first native bytes"
            );
        } else {
            assert!(!root.join("share ü/new-store").exists());
        }
        assert_eq!(
            fs::read(root.join("share ü/unrelated")).unwrap(),
            b"preserved"
        );
        db.admin.close().await;
        db.store.close().await;
    }
}

#[tokio::test]
async fn ordered_tree_rejects_replaced_ancestors_and_missing_intermediate_parents() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::create_dir(root.join("share")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    assert!(
        storage
            .inspect_tree("share/missing/owner", 64, 65536)
            .await
            .is_err()
    );
    let tree = storage
        .inspect_tree("share/owner", 64, 65536)
        .await
        .unwrap();
    fs::rename(root.join("share"), root.join("previous-share")).unwrap();
    fs::create_dir(root.join("share")).unwrap();
    assert!(matches!(
        storage
            .admission_ordered(
                vec![tree],
                vec![StorageChange::MakeDirectory {
                    path: "share/owner".into()
                }]
            )
            .await,
        Err(StorageError::Conflict)
    ));
    assert!(!root.join("share/owner").exists());
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn ordered_moves_recover_after_reusing_a_source_path_and_removing_empty_parents() {
    for (point, nth) in [
        (StoragePoint::AfterImagePublished, 1),
        (StoragePoint::AfterImagePublished, 2),
        (StoragePoint::StepRecorded, 1),
        (StoragePoint::StepRecorded, 2),
        (StoragePoint::BeforeImageMoved, 1),
        (StoragePoint::BeforeImageMoved, 2),
        (StoragePoint::StepRecorded, 4),
        (StoragePoint::OutcomeRecorded, 1),
    ] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        let root = &settings.committed_root;
        fs::create_dir_all(root.join("owner/active/sub")).unwrap();
        fs::create_dir_all(root.join("owner/trash/sub")).unwrap();
        fs::write(root.join("owner/active/sub/file"), b"newer bytes").unwrap();
        fs::write(root.join("owner/trash/sub/file"), b"older bytes").unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
        let versions = tree.entries();
        let changes = vec![
            StorageChange::Move {
                source: "owner/trash/sub/file".into(),
                target: "owner/trash/sub/file#older".into(),
                expected: versions["owner/trash/sub/file"].clone(),
            },
            StorageChange::Move {
                source: "owner/active/sub/file".into(),
                target: "owner/trash/sub/file".into(),
                expected: versions["owner/active/sub/file"].clone(),
            },
            StorageChange::RemoveEmptyDirectory {
                path: "owner/active/sub".into(),
                expected: versions["owner/active/sub"].clone(),
            },
            StorageChange::RemoveEmptyDirectory {
                path: "owner/active".into(),
                expected: versions["owner/active"].clone(),
            },
        ];
        let admission = storage
            .admission_ordered(vec![tree], changes)
            .await
            .unwrap();
        let op = db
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
                        targets: vec!["owner-files".into()],
                    })
                },
            )
            .await
            .unwrap()
            .operation
            .id;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        storage.prepare(&ticket).await.unwrap();
        assert_eq!(
            fs::read(root.join("owner/trash/sub/file")).unwrap(),
            b"older bytes"
        );
        let permit = db
            .store
            .record_decision(&op, 1, decision(Outcome::Commit))
            .await
            .unwrap();
        let interrupted = StorageParticipant::open(
            db.store.clone(),
            settings.clone(),
            Some(Arc::new(InterruptNth {
                point,
                target: nth,
                observed: AtomicUsize::new(0),
            })),
        )
        .await
        .unwrap();
        assert_eq!(
            interrupted.resolve(&permit, &ticket).await,
            Err(StorageError::Interrupted),
            "{point:?} occurrence {nth}"
        );
        let restarted = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        restarted.resolve(&permit, &ticket).await.unwrap();
        restarted.resolve(&permit, &ticket).await.unwrap();
        assert_eq!(
            fs::read(root.join("owner/trash/sub/file")).unwrap(),
            b"newer bytes"
        );
        assert_eq!(
            fs::read(root.join("owner/trash/sub/file#older")).unwrap(),
            b"older bytes"
        );
        assert!(!root.join("owner/active").exists());
        assert_eq!(
            db.store.participants(&op, 1).await.unwrap()[0].state(),
            ParticipantState::Committed
        );
        db.admin.close().await;
        db.store.close().await;
    }
}

#[tokio::test]
async fn ordered_admission_rejects_changed_trees_and_nonempty_cleanup_before_mutating() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::create_dir_all(root.join("owner/sub")).unwrap();
    fs::write(root.join("owner/sub/file"), b"original").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
    let source = tree.entries()["owner/sub/file"].clone();
    let directory = tree.entries()["owner/sub"].clone();
    assert!(matches!(
        storage
            .admission_ordered(
                vec![tree.clone()],
                vec![StorageChange::RemoveEmptyDirectory {
                    path: "owner/sub".into(),
                    expected: directory
                }]
            )
            .await,
        Err(StorageError::Conflict)
    ));
    fs::write(root.join("owner/unplanned"), b"concurrent").unwrap();
    assert!(matches!(
        storage
            .admission_ordered(
                vec![tree],
                vec![StorageChange::Move {
                    source: "owner/sub/file".into(),
                    target: "owner/moved".into(),
                    expected: source
                }]
            )
            .await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(fs::read(root.join("owner/sub/file")).unwrap(), b"original");
    assert!(!root.join("owner/moved").exists());
    assert!(matches!(
        storage.inspect_tree("owner", 1, 65536).await,
        Err(StorageError::Capacity)
    ));
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn ordered_abort_discards_only_staging_and_keeps_the_complete_source_tree() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::create_dir(root.join("owner")).unwrap();
    fs::write(root.join("owner/file"), b"original").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
    let image = storage
        .stage_copy("owner/file", &tree.entries()["owner/file"])
        .await
        .unwrap();
    let admission = storage
        .admission_ordered(
            vec![tree],
            vec![
                StorageChange::MakeDirectory {
                    path: "owner/snapshots".into(),
                },
                StorageChange::Put {
                    path: "owner/snapshots/version".into(),
                    expected: None,
                    content: image,
                },
            ],
        )
        .await
        .unwrap();
    let op = db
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
                    targets: vec!["owner-files".into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id;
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
    storage.resolve(&permit, &ticket).await.unwrap();
    assert_eq!(fs::read(root.join("owner/file")).unwrap(), b"original");
    assert!(!root.join("owner/snapshots").exists());
    assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    assert_eq!(
        db.store.participants(&op, 1).await.unwrap()[0].state(),
        ParticipantState::Aborted
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn native_afs_trash_plan_stages_history_and_commits_through_the_ordered_participant() {
    use openmis_compatibility::openbis_7_0::afs::operations::{Command, Limits, Place};
    use openmis_domain::files::LogicalPath;
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::create_dir_all(root.join("owner/.afs")).unwrap();
    fs::create_dir_all(root.join("owner/.afs.snapshots/file.bin")).unwrap();
    fs::create_dir_all(root.join("owner/.afs.trash/.afs.snapshots/file.bin")).unwrap();
    fs::write(root.join("owner/file.bin"), b"newer bytes").unwrap();
    fs::write(root.join("owner/.afs/file.bin-hash.md5"), b"native-cache").unwrap();
    fs::write(
        root.join("owner/.afs.snapshots/file.bin/new-version"),
        b"newer snapshot",
    )
    .unwrap();
    fs::write(root.join("owner/.afs.trash/file.bin"), b"older bytes").unwrap();
    fs::write(
        root.join("owner/.afs.trash/.afs.snapshots/file.bin/old-version"),
        b"older snapshot",
    )
    .unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
    let plan = openmis_coordination::afs::stage(
        &storage,
        BTreeMap::from([("native-owner".into(), tree)]),
        Command::Trash {
            source: Place {
                owner: "native-owner".into(),
                path: LogicalPath::parse("/file.bin").unwrap(),
            },
        },
        Limits {
            max_entries: 64,
            max_steps: 32,
        },
        |_| Ok("2026_12_29_10_11_12_123".into()),
        None,
    )
    .await
    .unwrap();
    let admission = storage
        .admission_ordered(plan.trees, plan.changes)
        .await
        .unwrap();
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/file.bin")).unwrap(),
        b"older bytes"
    );
    let op = db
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
                    targets: vec!["owner-files".into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    assert!(!root.join("owner/file.bin").exists());
    assert!(!root.join("owner/.afs.snapshots").exists());
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/file.bin")).unwrap(),
        b"newer bytes"
    );
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/file.bin#2026_12_29_10_11_12_123")).unwrap(),
        b"older bytes"
    );
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/.afs.snapshots/file.bin/new-version")).unwrap(),
        b"newer snapshot"
    );
    assert_eq!(
        fs::read(
            root.join(
                "owner/.afs.trash/.afs.snapshots/file.bin#2026_12_29_10_11_12_123/old-version"
            )
        )
        .unwrap(),
        b"older snapshot"
    );
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/.afs/file.bin-hash.md5")).unwrap(),
        b"native-cache"
    );
    db.admin.close().await;
    db.store.close().await;
}
