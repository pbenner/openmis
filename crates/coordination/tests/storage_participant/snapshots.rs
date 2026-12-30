use super::*;
use openmis_compatibility::openbis_7_0::afs::operations::Limits;
use openmis_coordination::afs::{
    AfsError, OwnerTree,
    snapshots::{capture, resolve},
};
use openmis_coordination::publication::{CommittedFiles, FileReadSettings};
use openmis_domain::files::{Error as RuleError, LogicalPath};

fn limits() -> Limits {
    Limits {
        max_entries: 64,
        max_steps: 32,
    }
}
fn paths() -> Vec<LogicalPath> {
    ["/first", "/empty"]
        .into_iter()
        .map(|p| LogicalPath::parse(p).unwrap())
        .collect()
}

#[tokio::test]
async fn snapshot_groups_capture_exact_versions_and_resolve_only_retained_snapshot_objects() {
    for outcome in [Outcome::Commit, Outcome::Abort] {
        let db = isolated::create().await;
        let settings = settings(&db.installation);
        let root = &settings.committed_root;
        fs::create_dir(root.join("owner")).unwrap();
        fs::write(root.join("owner/first"), b"captured bytes").unwrap();
        fs::write(root.join("owner/empty"), b"").unwrap();
        let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
            .await
            .unwrap();
        let reader = CommittedFiles::open(
            db.store.clone(),
            FileReadSettings {
                resource: storage.resource().into(),
                root: root.clone(),
                max_file_bytes: 1048576,
                max_open_files: 4,
                max_lifetime: std::time::Duration::from_secs(30),
                chunk_deadline: std::time::Duration::from_secs(5),
            },
        )
        .await
        .unwrap();
        let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
        let group = capture(
            &storage,
            "native-owner".into(),
            OwnerTree::existing(tree).unwrap(),
            paths(),
            1,
            limits(),
            |_| Ok("2025_01_01_00_00_00_001".into()),
        )
        .await
        .unwrap();
        assert_eq!(group.entries.len(), 2);
        assert!(!root.join("owner/.afs.snapshots").exists());
        let references: Vec<_> = group
            .entries
            .iter()
            .map(|e| {
                (
                    e.logical_path.clone(),
                    e.storage_reference().unwrap(),
                    e.version().unwrap(),
                    e.size_bytes(),
                )
            })
            .collect();
        assert!(
            references
                .iter()
                .all(|(_, _, version, _)| version.len() == 64)
        );
        let admission = storage
            .admission_ordered(group.publication.trees, group.publication.changes)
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
                        targets: vec!["owner".into()],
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
            .record_decision(&op, 1, decision(outcome))
            .await
            .unwrap();
        storage.resolve(&permit, &ticket).await.unwrap();
        let inventory = reader.inspect_tree("owner", 64, 65536).await.unwrap();
        for (logical, reference, version, size) in &references {
            let selected =
                resolve(reference, version, storage.resource(), "owner", &inventory).unwrap();
            if outcome == Outcome::Abort {
                assert!(selected.is_none());
                continue;
            }
            let selected = selected.unwrap();
            let bytes = fs::read(root.join(&selected.path)).unwrap();
            assert_eq!(bytes.len() as u64, *size);
            assert_eq!(
                bytes,
                if logical.as_str() == "/first" {
                    b"captured bytes".as_slice()
                } else {
                    b"".as_slice()
                }
            );
            assert!(
                resolve(reference, version, "different-storage", "owner", &inventory)
                    .unwrap()
                    .is_none()
            );
        }
        if outcome == Outcome::Commit {
            let captured = references
                .iter()
                .find(|r| r.0.as_str() == "/first")
                .unwrap();
            let reference = &captured.1;
            let version = &captured.2;
            fs::create_dir(root.join("owner/renamed")).unwrap();
            fs::rename(
                root.join("owner/.afs.snapshots"),
                root.join("owner/renamed/.afs.snapshots"),
            )
            .unwrap();
            let moved = reader.inspect_tree("owner", 64, 65536).await.unwrap();
            let selected = resolve(reference, version, storage.resource(), "owner", &moved)
                .unwrap()
                .unwrap();
            assert!(selected.path.starts_with("owner/renamed/.afs.snapshots/"));
            // Moving that exact inode into the active area must not make it an
            // acceptable fallback for a retained snapshot that no longer exists.
            fs::rename(
                root.join(&selected.path),
                root.join("owner/same-bytes-current"),
            )
            .unwrap();
            let missing = reader.inspect_tree("owner", 64, 65536).await.unwrap();
            assert!(
                resolve(reference, version, storage.resource(), "owner", &missing)
                    .unwrap()
                    .is_none()
            );
            // Recreating the old snapshot path with identical content has a new
            // native object identity and cannot satisfy the captured version.
            fs::write(root.join(&selected.path), b"captured bytes").unwrap();
            let replaced = reader.inspect_tree("owner", 64, 65536).await.unwrap();
            assert!(
                resolve(reference, version, storage.resource(), "owner", &replaced)
                    .unwrap()
                    .is_none()
            );
        } else {
            assert!(!root.join("owner/.afs.snapshots").exists());
        }
        db.admin.close().await;
        db.store.close().await;
    }
}

#[tokio::test]
async fn snapshot_group_duplicates_and_combined_budget_fail_before_copy_staging() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    fs::create_dir(settings.committed_root.join("owner")).unwrap();
    fs::write(settings.committed_root.join("owner/first"), b"first").unwrap();
    fs::write(settings.committed_root.join("owner/empty"), b"").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    for duplicate in [true, false] {
        let tree = storage.inspect_tree("owner", 64, 65536).await.unwrap();
        let selected = if duplicate {
            vec![paths()[0].clone(); 2]
        } else {
            paths()
        };
        let result = capture(
            &storage,
            "native-owner".into(),
            OwnerTree::existing(tree).unwrap(),
            selected,
            1,
            Limits {
                max_entries: 64,
                max_steps: 3,
            },
            |_| Ok("2025_01_01_00_00_00_001".into()),
        )
        .await;
        assert!(
            matches!(result, Err(AfsError::Rule(e)) if e == if duplicate { RuleError::Duplicate } else { RuleError::Capacity })
        );
        assert_eq!(fs::read_dir(&settings.staging_root).unwrap().count(), 0);
    }
    db.admin.close().await;
    db.store.close().await;
}
