use super::*;
use openmis_compatibility::openbis_7_0::{
    afs::operations::{Limits, Place},
    storage::CommittedLocation,
};
use openmis_coordination::afs::{OwnerTree, stage_uploads};
use openmis_domain::files::LogicalPath;
#[tokio::test]
async fn new_afs_uploads_share_parents_and_commit_abort_or_resume_as_one_tree() {
    for (fresh, outcome) in [
        (true, Outcome::Commit),
        (true, Outcome::Abort),
        (false, Outcome::Commit),
        (false, Outcome::Abort),
    ] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        let root = &settings.committed_root;
        fs::create_dir(root.join("share")).unwrap();
        let location = CommittedLocation {
            resource: settings.resource.clone(),
            relative_directory: "share/store/aa/bb/cc/owner".into(),
        };
        let owner = root.join(&location.relative_directory);
        if !fresh {
            fs::create_dir_all(owner.join(".afs")).unwrap();
            fs::write(owner.join(".afs/value-hash.md5"), b"stale native cache").unwrap();
            fs::write(owner.join("unrelated"), b"preserved").unwrap();
        }
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let selection = OwnerTree::capture(&storage, &location, 64, 65536)
            .await
            .unwrap();
        let mut files = BTreeMap::new();
        for (path, bytes) in [
            ("/value", b"new bytes".as_slice()),
            ("/nested ü/empty", b"".as_slice()),
            ("/nested ü/second", b"other".as_slice()),
        ] {
            files.insert(
                Place {
                    owner: "owner".into(),
                    path: LogicalPath::parse(path).unwrap(),
                },
                storage.stage(Cursor::new(bytes)).await.unwrap(),
            );
        }
        let plan = stage_uploads(
            &storage,
            BTreeMap::from([("owner".into(), selection)]),
            files,
            Limits {
                max_entries: 64,
                max_steps: 32,
            },
            |_| unreachable!(),
        )
        .await
        .unwrap();
        assert!(!owner.join("value").exists());
        let admission = storage
            .admission_ordered(plan.trees, plan.changes)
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
                        targets: vec!["afs-upload".into()],
                    })
                },
            )
            .await
            .unwrap()
            .operation
            .id;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        storage.prepare(&ticket).await.unwrap();
        assert!(!owner.join("value").exists());
        let permit = db
            .store
            .record_decision(&op, 1, decision(outcome))
            .await
            .unwrap();
        if outcome == Outcome::Commit {
            let interrupted = StorageParticipant::open(
                db.store.clone(),
                settings.clone(),
                Some(Arc::new(InterruptOnce {
                    point: StoragePoint::StepRecorded,
                    hit: AtomicBool::new(false),
                })),
            )
            .await
            .unwrap();
            assert_eq!(
                interrupted.resolve(&permit, &ticket).await,
                Err(StorageError::Interrupted)
            );
            drop(interrupted);
        }
        storage.resolve(&permit, &ticket).await.unwrap();
        storage.resolve(&permit, &ticket).await.unwrap();
        if outcome == Outcome::Commit {
            assert_eq!(fs::read(owner.join("value")).unwrap(), b"new bytes");
            assert_eq!(fs::read(owner.join("nested ü/empty")).unwrap(), b"");
            assert_eq!(fs::read(owner.join("nested ü/second")).unwrap(), b"other");
            assert!(!owner.join(".afs/value-hash.md5").exists());
        } else {
            assert!(!owner.join("value").exists());
            assert!(!owner.join("nested ü").exists());
            if fresh {
                assert!(!root.join("share/store").exists());
            } else {
                assert_eq!(
                    fs::read(owner.join(".afs/value-hash.md5")).unwrap(),
                    b"stale native cache"
                );
            }
        }
        if !fresh {
            assert_eq!(fs::read(owner.join("unrelated")).unwrap(), b"preserved");
        }
    }
}
