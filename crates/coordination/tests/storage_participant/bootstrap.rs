use super::*;
use openmis_compatibility::openbis_7_0::{
    afs::operations::{Command, Limits, Place},
    storage::CommittedLocation,
};
use openmis_coordination::afs::{OwnerTree, stage_selected};
use openmis_domain::files::LogicalPath;

#[tokio::test]
async fn first_owner_copy_or_directory_creation_stages_every_missing_ancestor() {
    for copy in [false, true] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        let root = &settings.committed_root;
        fs::create_dir_all(root.join("source-owner/.afs.snapshots/file")).unwrap();
        fs::write(root.join("source-owner/file"), b"current").unwrap();
        fs::write(
            root.join("source-owner/.afs.snapshots/file/older"),
            b"older",
        )
        .unwrap();
        fs::create_dir(root.join("share ü")).unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let target = CommittedLocation {
            resource: settings.resource.clone(),
            relative_directory: "share ü/new-store/ab/cd/ef/owner".into(),
        };
        let source = CommittedLocation {
            resource: settings.resource.clone(),
            relative_directory: "source-owner".into(),
        };
        let place = |owner: &str, path: &str| Place {
            owner: owner.into(),
            path: LogicalPath::parse(path).unwrap(),
        };
        let selected = OwnerTree::capture(&storage, &target, 64, 65536)
            .await
            .unwrap();
        assert_eq!(selected.location(), target.relative_directory);
        let mut wrong = target.clone();
        wrong.resource = "wrong-participant".into();
        assert!(
            OwnerTree::capture(&storage, &wrong, 64, 65536)
                .await
                .is_err()
        );
        let mut owners = BTreeMap::from([("target".into(), selected)]);
        let command = if copy {
            owners.insert(
                "source".into(),
                OwnerTree::capture(&storage, &source, 64, 65536)
                    .await
                    .unwrap(),
            );
            Command::Copy {
                source: place("source", "/file"),
                target: place("target", "/copy"),
            }
        } else {
            Command::CreateDirectory {
                target: place("target", "/folder"),
            }
        };
        let plan = stage_selected(
            &storage,
            owners,
            command,
            Limits {
                max_entries: 64,
                max_steps: 32,
            },
            |_| unreachable!("No native timestamp needed"),
            None,
        )
        .await
        .unwrap();
        assert!(!root.join("share ü/new-store").exists());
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
                        targets: vec!["initial-owner".into()],
                    })
                },
            )
            .await
            .unwrap()
            .operation
            .id;
        let ticket = db.store.participants(&op, 1).await.unwrap().pop().unwrap();
        storage.prepare(&ticket).await.unwrap();
        assert!(!root.join("share ü/new-store").exists());
        let permit = db
            .store
            .record_decision(&op, 1, decision(Outcome::Commit))
            .await
            .unwrap();
        storage.resolve(&permit, &ticket).await.unwrap();
        let destination = root.join(&target.relative_directory);
        if copy {
            assert_eq!(fs::read(destination.join("copy")).unwrap(), b"current");
            assert!(!destination.join(".afs.snapshots").exists());
        } else {
            assert!(destination.join("folder").is_dir());
        }
        assert_eq!(
            fs::read(root.join("source-owner/file")).unwrap(),
            b"current"
        );
        assert_eq!(
            fs::read(root.join("source-owner/.afs.snapshots/file/older")).unwrap(),
            b"older"
        );
        db.admin.close().await;
        db.store.close().await;
    }
}
