use super::*;
use openmis_compatibility::openbis_7_0::afs::operations::{Command, Limits, Place};
use openmis_domain::files::LogicalPath;
use std::time::Duration;

#[tokio::test]
async fn final_directory_observation_budget_is_checked_before_admission() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let owner = "a".repeat(200);
    fs::create_dir(settings.committed_root.join(&owner)).unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings, None)
        .await
        .unwrap();
    let tree = storage.inspect_tree(&owner, 64, 1500).await.unwrap();
    let child = format!("{owner}/{}", "b".repeat(200));
    assert!(matches!(
        storage
            .admission_ordered(
                vec![tree],
                vec![StorageChange::MakeDirectory { path: child }]
            )
            .await,
        Err(StorageError::Capacity)
    ));
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn mixed_kind_trash_uses_the_observed_directory_time_and_rejects_stale_observations() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::create_dir_all(root.join("owner/.afs.trash/entry")).unwrap();
    fs::write(root.join("owner/.afs.trash/entry/retained"), b"older").unwrap();
    fs::write(root.join("owner/entry"), b"newer").unwrap();
    let path = root.join("owner/.afs.trash/entry");
    let modified = 1735689600123u64;
    let set_time = |millis| {
        fs::File::open(&path)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_millis(millis)),
            )
            .unwrap()
    };
    set_time(modified);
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
                path: LogicalPath::parse("/entry").unwrap(),
            },
        },
        Limits {
            max_entries: 64,
            max_steps: 32,
        },
        |time| {
            assert_eq!(time, modified as i64);
            Ok("2025_01_01_00_00_00_123".into())
        },
        None,
    )
    .await
    .unwrap();
    set_time(modified + 1000);
    assert!(matches!(
        storage
            .admission_ordered(
                plan.trees.clone(),
                vec![StorageChange::Move {
                    source: "owner/entry".into(),
                    target: "owner/renamed".into(),
                    expected: plan.trees[0].entries()["owner/entry"].clone()
                }]
            )
            .await,
        Err(StorageError::Conflict)
    ));
    set_time(modified);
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
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/entry")).unwrap(),
        b"newer"
    );
    assert_eq!(
        fs::read(root.join("owner/.afs.trash/entry#2025_01_01_00_00_00_123/retained")).unwrap(),
        b"older"
    );
    assert!(!root.join("owner/entry").exists());
    db.admin.close().await;
    db.store.close().await;
}
