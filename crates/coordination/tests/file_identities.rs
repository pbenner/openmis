//! Control/descriptor identity composition with isolated POSIX roots. No native
//! owner authorization or native AFS operation compatibility is claimed here.
#[path = "file_identities/annotations.rs"]
mod annotations;
#[path = "file_identities/fixture.rs"]
mod fixture;
#[path = "support/isolated.rs"]
mod isolated;
#[path = "file_identities/work.rs"]
mod work;
use fixture::fixture;
use openmis_compatibility::openbis_7_0::records::ReadBarrier;
use openmis_coordination::{
    control::ControlStore,
    coordinator::{Coordinator, CoordinatorError, Execution, ResultVerifier},
    file_extensions::OwnerRef,
    file_identities::{BindingChange, FileBinding, FileObservation},
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
    storage_participant::{StorageChange, StorageParticipant},
};
use serde_json::json;
use std::{collections::BTreeMap, fs, io::Cursor, sync::Arc};
use work::*;
fn owner() -> OwnerRef {
    OwnerRef {
        kind: "objects".into(),
        id: "owner ü".into(),
    }
}

#[tokio::test]
async fn observations_preserve_renamed_ids_and_reject_stale_or_unrelated_permits() {
    let f = fixture().await;
    let root = &f.settings.committed_root;
    fs::write(root.join("original"), b"same bytes").unwrap();
    let original = f.register("original", owner()).await;
    assert_eq!(f.register("original", owner()).await, original);
    let scopes = vec![
        owner().scope(),
        openmis_compatibility::openbis_7_0::storage::storage_resource("storage-main"),
    ];
    let stale = f.publication.enter(scopes.clone()).await.unwrap();
    let observation = f.observation("original", owner()).await;
    fs::rename(root.join("original"), root.join("renamed ü")).unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
        .bind(owner().scope()).execute(&f.db.admin).await.unwrap();
    let renamed = f.register("renamed ü", owner()).await;
    assert_eq!(renamed.id, original.id);
    assert!(
        f.publication
            .observe_file_identities(&stale, vec![observation])
            .await
            .is_err()
    );
    assert_eq!(
        f.db.store.file_binding(&original.id).await.unwrap(),
        Some(renamed.clone())
    );
    assert!(f.publication.finish(stale).await.is_err());
    let wrong = f.publication.enter(vec!["unrelated".into()]).await.unwrap();
    assert!(
        f.publication
            .observe_file_identities(&wrong, vec![f.observation("renamed ü", owner()).await])
            .await
            .is_err()
    );
    f.publication.finish(wrong).await.unwrap();
    let foreign = Publication::new(
        f.db.store.clone(),
        openmis_coordination::publication::ReadLimits {
            max_resources: 16,
            max_response_bytes: 8192,
            max_active_reads: 2,
            max_wait: std::time::Duration::ZERO,
            poll_interval: std::time::Duration::from_millis(10),
            deadline: std::time::Duration::from_secs(5),
        },
    )
    .unwrap();
    let permit = foreign.enter(scopes).await.unwrap();
    assert!(
        f.publication
            .observe_file_identities(&permit, vec![f.observation("renamed ü", owner()).await])
            .await
            .is_err()
    );
    foreign.finish(permit).await.unwrap();
    fs::write(root.join("original"), b"same bytes").unwrap();
    assert_ne!(f.register("original", owner()).await.id, original.id);
}

#[tokio::test]
async fn replacement_bindings_remain_private_until_commit_and_recover_without_restaging() {
    for (fresh, abort, interrupt) in [
        (true, false, false),
        (true, true, false),
        (false, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let f = fixture().await;
        let root = &f.settings.committed_root;
        let before = if fresh {
            None
        } else {
            fs::write(root.join("file"), b"original bytes").unwrap();
            Some(f.register("file", owner()).await)
        };
        let version = f.storage.inspect("file").await.unwrap();
        let before_object = if let Some(version) = &version {
            Some(f.storage.object_identity("file", version).await.unwrap())
        } else {
            None
        };
        let image = f
            .storage
            .stage(Cursor::new(b"replacement".to_vec()))
            .await
            .unwrap();
        let after_object = f.storage.staged_identity(&image).await.unwrap();
        let id = if let Some(before) = &before {
            before.id.clone()
        } else {
            f.db.store.allocate_file_identity().await.unwrap()
        };
        let after = FileBinding {
            id: id.clone(),
            owner: owner(),
            resource: f.settings.resource.clone(),
            logical_path: "/file".into(),
            object_key: after_object.key(),
        };
        let change = BindingChange {
            before: before.clone(),
            after: Some(after.clone()),
        };
        let verifier = Verified {
            storage: f.storage.clone(),
            path: "file".into(),
            before: before_object,
            after: Some(after_object),
        };
        let coordinator = f
            .coordinator(if interrupt {
                Some(Arc::new(Interrupt))
            } else {
                None
            })
            .await;
        let result = coordinator
            .execute(
                request(&change, "replacement"),
                Work {
                    store: f.db.store.clone(),
                    change,
                    storage: Some(StorageChange::Put {
                        path: "file".into(),
                        expected: version,
                        content: image,
                    }),
                    abort,
                },
                &verifier,
            )
            .await
            .unwrap();
        assert_eq!(f.db.store.file_binding(&id).await.unwrap(), before);
        let proof = match result {
            Execution::Resolved(proof) => proof,
            Execution::Pending {
                operation_id,
                error,
            } => {
                assert!(interrupt);
                assert_eq!(error, CoordinatorError::Interrupted);
                drop(coordinator);
                let restarted = f.coordinator(None).await;
                let Execution::Resolved(proof) = restarted
                    .resume_decided(&operation_id, &verifier)
                    .await
                    .unwrap()
                else {
                    panic!("Expected decided recovery")
                };
                proof
            }
            _ => panic!("Fresh operation expected"),
        };
        assert_eq!(f.db.store.file_binding(&id).await.unwrap(), before);
        let operation = f.publication.publish(proof).await.unwrap();
        assert_eq!(
            operation.state,
            if abort {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        assert_eq!(
            f.db.store.file_binding(&id).await.unwrap(),
            if abort { before } else { Some(after) }
        );
        if !abort {
            assert_eq!(f.register("file", owner()).await.id, id);
        }
    }
}

#[tokio::test]
async fn annotations_follow_coordinated_owner_moves_and_purge_does_not_recycle_identity() {
    let f = fixture().await;
    fs::write(
        f.settings.committed_root.join("source"),
        b"retained description",
    )
    .unwrap();
    let before = f.register("source", owner()).await;
    annotations::annotate(&f, &before).await;
    let version = f.storage.inspect("source").await.unwrap().unwrap();
    let object = f.storage.object_identity("source", &version).await.unwrap();
    let destination = OwnerRef {
        kind: "collections".into(),
        id: "other owner".into(),
    };
    let mut after = before.clone();
    after.owner = destination.clone();
    after.logical_path = "/moved".into();
    let change = BindingChange {
        before: Some(before.clone()),
        after: Some(after.clone()),
    };
    let verifier = Verified {
        storage: f.storage.clone(),
        path: "moved".into(),
        before: None,
        after: Some(object.clone()),
    };
    let coordinator = f.coordinator(None).await;
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&change, "move"),
            Work {
                store: f.db.store.clone(),
                change,
                storage: Some(StorageChange::Move {
                    source: "source".into(),
                    target: "moved".into(),
                    expected: version,
                }),
                abort: false,
            },
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Move resolved")
    };
    assert_eq!(
        f.db.store.file_binding(&before.id).await.unwrap(),
        Some(before.clone())
    );
    let result = f.publication.publish(proof).await.unwrap();
    assert_eq!(result.state, OperationState::Completed);
    assert!(
        f.db.store
            .file_annotation(&owner(), &before.id)
            .await
            .is_err()
    );
    let annotation =
        f.db.store
            .file_annotation(&destination, &before.id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(annotation.owner, destination);
    assert_eq!(annotation.content.description, "operator note ü");
    let historical_owner: String = sqlx::query_scalar(
        "SELECT owner_id FROM openmis_control.file_annotation_event WHERE file_id=$1",
    )
    .bind(&before.id)
    .fetch_one(&f.db.admin)
    .await
    .unwrap();
    assert_eq!(historical_owner, owner().id);
    let version = f.storage.inspect("moved").await.unwrap().unwrap();
    let change = BindingChange {
        before: Some(after),
        after: None,
    };
    let verifier = Verified {
        storage: f.storage.clone(),
        path: "moved".into(),
        before: Some(object),
        after: None,
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&change, "purge"),
            Work {
                store: f.db.store.clone(),
                change,
                storage: Some(StorageChange::Remove {
                    path: "moved".into(),
                    expected: version,
                }),
                abort: false,
            },
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Purge resolved")
    };
    assert_eq!(
        f.publication.publish(proof).await.unwrap().state,
        OperationState::Completed
    );
    assert!(f.db.store.file_binding(&before.id).await.unwrap().is_none());
    assert!(
        f.db.store
            .file_annotation(&destination, &before.id)
            .await
            .is_err()
    );
    fs::write(
        f.settings.committed_root.join("moved"),
        b"retained description",
    )
    .unwrap();
    let recreated = f.register("moved", destination.clone()).await;
    assert_ne!(recreated.id, before.id);
    assert!(
        f.db.store
            .file_annotation(&destination, &recreated.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn stale_bindings_and_alias_theft_abort_before_any_identity_or_bytes_are_published() {
    for steal in [false, true] {
        let f = fixture().await;
        fs::write(f.settings.committed_root.join("file"), b"original").unwrap();
        let original = f.register("file", owner()).await;
        let version = f.storage.inspect("file").await.unwrap().unwrap();
        let object = f.storage.object_identity("file", &version).await.unwrap();
        let image = f
            .storage
            .stage(Cursor::new(b"changed".to_vec()))
            .await
            .unwrap();
        let actual_after = f.storage.staged_identity(&image).await.unwrap();
        let mut before = original.clone();
        before.logical_path = "/wrong".into();
        let mut after = original.clone();
        let change = if steal {
            after.id = f.db.store.allocate_file_identity().await.unwrap();
            BindingChange {
                before: None,
                after: Some(after),
            }
        } else {
            after.object_key = actual_after.key();
            BindingChange {
                before: Some(before),
                after: Some(after),
            }
        };
        let verifier = Verified {
            storage: f.storage.clone(),
            path: "file".into(),
            before: Some(object),
            after: Some(actual_after),
        };
        let Execution::Resolved(proof) = f
            .coordinator(None)
            .await
            .execute(
                request(&change, "rejected"),
                Work {
                    store: f.db.store.clone(),
                    change,
                    storage: Some(StorageChange::Put {
                        path: "file".into(),
                        expected: Some(version),
                        content: image,
                    }),
                    abort: false,
                },
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Rejected work resolves abort")
        };
        assert_eq!(
            f.publication.publish(proof).await.unwrap().state,
            OperationState::Failed
        );
        assert_eq!(
            f.db.store.file_binding(&original.id).await.unwrap(),
            Some(original)
        );
        assert_eq!(
            fs::read(f.settings.committed_root.join("file")).unwrap(),
            b"original"
        );
    }
}
