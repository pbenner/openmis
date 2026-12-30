use super::*;
use openmis_coordination::storage_participant::{StagedContent, StagedTree};

async fn tree(storage: &StorageParticipant) -> (StagedTree, Vec<StagedContent>) {
    let mut inputs = BTreeMap::new();
    let mut sources = Vec::new();
    for (path, bytes) in [
        ("original/payload/測定.bin", b"123456789".as_slice()),
        ("original/payload/sample:1/empty", b"".as_slice()),
    ] {
        let content = storage.stage(Cursor::new(bytes)).await.unwrap();
        sources.push(content.clone());
        inputs.insert(path.into(), content);
    }
    (
        storage.stage_tree(inputs, 64, 65536).await.unwrap(),
        sources,
    )
}
async fn admission(
    db: &isolated::IsolatedStore,
    storage: &StorageParticipant,
    content: StagedTree,
) -> String {
    let before = storage
        .inspect_tree("share/dataset", 64, 65536)
        .await
        .unwrap();
    let admission = storage
        .admission_ordered(
            vec![before],
            vec![StorageChange::PutTree {
                path: "share/dataset".into(),
                content,
            }],
        )
        .await
        .unwrap();
    db.store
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
                    targets: vec!["dataset-tree".into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id
}

#[tokio::test]
async fn complete_staged_tree_preserves_index_metadata_across_commit_abort_and_recovery() {
    for (outcome, point) in [
        (Outcome::Commit, StoragePoint::AfterImagePublished),
        (Outcome::Commit, StoragePoint::StepRecorded),
        (Outcome::Abort, StoragePoint::ArtifactRemoved),
    ] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        fs::create_dir(settings.committed_root.join("share")).unwrap();
        fs::write(
            settings.committed_root.join("share/unrelated"),
            b"preserved",
        )
        .unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let (tree, sources) = tree(&storage).await;
        let index = tree.entries().clone();
        assert_eq!(index[""].size_bytes, 9);
        assert_eq!(index["original/payload/測定.bin"].crc32, Some(-873187034));
        assert_eq!(index["original/payload/sample:1/empty"].crc32, Some(0));
        assert_eq!(index.len(), 6);
        let op = admission(&db, &storage, tree).await;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        let projection = storage.admitted_projection(&ticket).await.unwrap();
        assert_eq!(projection.objects.len(), index.len());
        let intent: serde_json::Value = sqlx::query_scalar(
            "SELECT manifest FROM openmis_control.storage_intent WHERE operation_id=$1",
        )
        .bind(&op)
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert_eq!(intent["format"], "openmis.storage-intent/3");
        storage.prepare(&ticket).await.unwrap();
        assert!(!settings.committed_root.join("share/dataset").exists());
        let permit = db
            .store
            .record_decision(&op, 1, decision(outcome))
            .await
            .unwrap();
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
            for (path, expected) in &projection.objects {
                assert_eq!(
                    storage.inspect_object(path).await.unwrap().as_ref(),
                    Some(expected)
                );
            }
            let root = settings.committed_root.join("share/dataset");
            assert_eq!(
                fs::read(root.join("original/payload/測定.bin")).unwrap(),
                b"123456789"
            );
            for (path, entry) in index {
                let stat = fs::metadata(root.join(path)).unwrap();
                assert_eq!(entry.directory, stat.is_dir());
                assert_eq!(
                    entry.modified_unix_millis,
                    stat.mtime() * 1000 + stat.mtime_nsec() / 1_000_000
                );
            }
        } else {
            assert!(!settings.committed_root.join("share/dataset").exists());
        }
        for source in sources {
            storage
                .verify_staged(&source.reference().unwrap())
                .await
                .unwrap();
        }
        assert_eq!(
            fs::read(settings.committed_root.join("share/unrelated")).unwrap(),
            b"preserved"
        );
    }
}

#[tokio::test]
async fn staged_tree_rejects_bad_paths_limits_changed_children_and_overlapping_effects() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("share")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let file = storage.stage(Cursor::new(b"bytes")).await.unwrap();
    for inputs in [
        BTreeMap::from([("../escape".into(), file.clone())]),
        BTreeMap::from([
            ("file".into(), file.clone()),
            ("file/child".into(), file.clone()),
        ]),
    ] {
        assert!(storage.stage_tree(inputs, 64, 65536).await.is_err());
    }
    assert_eq!(
        storage
            .stage_tree(BTreeMap::from([("a/b/c".into(), file.clone())]), 3, 65536)
            .await
            .unwrap_err(),
        StorageError::Capacity
    );
    let (staged, _) = tree(&storage).await;
    let before = storage
        .inspect_tree("share/dataset", 64, 65536)
        .await
        .unwrap();
    assert!(
        storage
            .admission_ordered(
                vec![before.clone()],
                vec![
                    StorageChange::PutTree {
                        path: "share/dataset".into(),
                        content: staged.clone()
                    },
                    StorageChange::Put {
                        path: "share/dataset/extra".into(),
                        expected: None,
                        content: file
                    },
                ]
            )
            .await
            .is_err()
    );
    let private = fs::read_dir(&settings.staging_root)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.file_type().unwrap().is_dir())
        .unwrap()
        .path();
    fs::write(private.join("unexpected"), b"not admitted").unwrap();
    assert!(
        storage
            .admission_ordered(
                vec![before],
                vec![StorageChange::PutTree {
                    path: "share/dataset".into(),
                    content: staged
                }]
            )
            .await
            .is_err()
    );
    assert!(!settings.committed_root.join("share/dataset").exists());
}

#[tokio::test]
async fn staged_tree_abort_does_not_remove_an_unrecorded_child() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("share")).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let (tree, _) = tree(&storage).await;
    let private = fs::read_dir(&settings.staging_root)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.file_type().unwrap().is_dir())
        .unwrap()
        .path();
    let op = admission(&db, &storage, tree).await;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Abort))
        .await
        .unwrap();
    fs::write(private.join("foreign"), b"preserve").unwrap();
    assert_eq!(
        storage.resolve(&permit, &ticket).await,
        Err(StorageError::IntegrityIncident)
    );
    assert_eq!(fs::read(private.join("foreign")).unwrap(), b"preserve");
    assert_eq!(
        fs::read(private.join("original/payload/測定.bin")).unwrap(),
        b"123456789"
    );
    assert!(!settings.committed_root.join("share/dataset").exists());
}

#[tokio::test]
async fn dataset_tree_plans_missing_ancestors_without_writing_or_replacing_native_paths() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("share")).unwrap();
    fs::write(
        settings.committed_root.join("share/existing-file"),
        b"preserved",
    )
    .unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let (tree, _) = tree(&storage).await;
    for path in ["share", "share/existing-file/child", "../escape"] {
        assert!(
            storage
                .plan_tree_publication(path, tree.clone(), 64, 65536)
                .await
                .is_err()
        );
    }
    assert!(matches!(
        storage
            .plan_tree_publication("share/store/aa/bb/dataset", tree.clone(), 7, 65536)
            .await,
        Err(StorageError::Capacity)
    ));
    let selection = storage
        .plan_tree_publication("share/store/aa/bb/dataset", tree, 64, 65536)
        .await
        .unwrap();
    assert_eq!(selection.before.root(), "share/store");
    assert!(selection.before.entries().is_empty());
    assert_eq!(selection.changes.len(), 4);
    assert!(!settings.committed_root.join("share/store").exists());
    let admission = storage
        .admission_ordered(vec![selection.before], selection.changes)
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
                    targets: vec!["dataset-tree".into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id;
    let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
    storage.prepare(&ticket).await.unwrap();
    assert!(!settings.committed_root.join("share/store").exists());
    let permit = db
        .store
        .record_decision(&op, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    assert_eq!(
        fs::read(
            settings
                .committed_root
                .join("share/store/aa/bb/dataset/original/payload/測定.bin")
        )
        .unwrap(),
        b"123456789"
    );
    assert_eq!(
        fs::read(settings.committed_root.join("share/existing-file")).unwrap(),
        b"preserved"
    );
}
