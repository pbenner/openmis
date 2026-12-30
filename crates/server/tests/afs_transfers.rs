//! Transfer publication against fresh native database copies and explicit roots.
#[path = "afs_transfers/admission.rs"]
mod admission;
#[path = "afs_transfers/dispatch.rs"]
mod dispatch;
#[path = "afs_transfers/downloads.rs"]
mod downloads;
#[path = "afs_transfers/file_http.rs"]
mod file_http;
#[path = "afs_transfers/file_mutations.rs"]
mod file_mutations;
#[path = "afs_publication/fixture.rs"]
mod fixture;
#[path = "model_activation/fixture.rs"]
#[allow(dead_code, reason = "Shared isolated fixture includes model helpers.")]
mod model_fixture;
#[path = "afs_transfers/pinned.rs"]
mod pinned;
#[path = "afs_transfers/preconditions.rs"]
mod preconditions;
#[path = "afs_publication/reads.rs"]
#[allow(
    dead_code,
    reason = "Shared native reader factory also has assertions."
)]
mod reads;
#[path = "afs_transfers/setup.rs"]
mod setup;
#[path = "afs_transfers/transfer_http.rs"]
mod transfer_http;
#[path = "afs_transfers/uploads.rs"]
mod uploads;
#[path = "afs_transfers/views.rs"]
mod views;
#[path = "afs_transfers/work.rs"]
mod work;
use openmis_compatibility::openbis_7_0::storage::{CommittedLocation, StoreBindings};
use openmis_domain::files::Owner;
use serde_json::{Value, json};
use std::{fs, sync::Arc};

#[tokio::test]
async fn initial_upload_commits_aborts_or_recovers_without_publishing_early() {
    for (abort, interrupt) in [(false, false), (true, false), (false, true)] {
        let env = setup::Environment::new().await;
        let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
        let contents: &[(&str, &[u8])] = &[
            ("root.bin", b"initial\0bytes\xff"),
            ("nested ü/empty", b""),
            ("nested ü/value", b"nested contents"),
        ];
        let (transfer, request, upload) = env.upload("initial", target, contents).await;
        let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
        env.stop
            .store(interrupt, std::sync::atomic::Ordering::SeqCst);
        let proof = env.execute(request, mutation, abort, &transfer).await;
        assert!(
            env.f
                .store
                .transfer_published_resources(&env.f.actor, &transfer.id)
                .await
                .unwrap()
                .is_none()
        );
        let intent = env
            .f
            .store
            .file_binding_intent(proof.operation_id())
            .await
            .unwrap()
            .unwrap();
        for change in &intent {
            assert!(
                env.f
                    .store
                    .file_binding(&change.after.as_ref().unwrap().id)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        let receipt = env.f.publication.publish(proof).await.unwrap();
        assert_eq!(
            receipt.state,
            if abort {
                openmis_coordination::operation::OperationState::Failed
            } else {
                openmis_coordination::operation::OperationState::Completed
            }
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&env.owner)
            .fetch_one(&env.f.native)
            .await
            .unwrap();
        assert_eq!(count, if abort { 0 } else { 1 });
        if abort {
            for change in &intent {
                assert!(
                    env.f
                        .store
                        .file_binding(&change.after.as_ref().unwrap().id)
                        .await
                        .unwrap()
                        .is_none()
                );
            }
        } else {
            let resources = env
                .f
                .store
                .transfer_published_resources(&env.f.actor, &transfer.id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resources.len(), contents.len());
            for (resource, (path, expected)) in resources.iter().zip(contents) {
                let resolved = env
                    .reads
                    .resolve(&env.f.actor, 1002, &resource.id)
                    .await
                    .unwrap();
                assert_eq!(resolved.entry.binding.logical_path, format!("/{path}"));
                let location = resolved.view.owner.location.unwrap();
                assert_eq!(
                    fs::read(
                        env.storage
                            .committed_root
                            .join(location.relative_directory)
                            .join(path)
                    )
                    .unwrap(),
                    *expected
                );
            }
        }
        env.close().await;
    }
}

#[tokio::test]
async fn replacement_retains_identity_and_recovers_without_changing_the_filename() {
    for (abort, interrupt) in [(false, false), (true, false), (false, true)] {
        let env = setup::Environment::new().await;
        let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
        let (initial, request, upload) = env
            .upload("original", target, &[("original ü", b"before")])
            .await;
        let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
        let proof = env.execute(request, mutation, false, &initial).await;
        env.f.publication.publish(proof).await.unwrap();
        let id = env
            .f
            .store
            .transfer_published_resources(&env.f.actor, &initial.id)
            .await
            .unwrap()
            .unwrap()[0]
            .id
            .clone();
        let before = env.reads.resolve(&env.f.actor, 1002, &id).await.unwrap();
        let target = json!({"kind":"entity_file_replacement","file_id":id,"expected_revision":before.entry.revision});
        let (transfer, request, upload) = env
            .upload(
                "replacement",
                target,
                &[("different basename", b"after replacement")],
            )
            .await;
        let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
        env.stop
            .store(interrupt, std::sync::atomic::Ordering::SeqCst);
        let proof = env.execute(request, mutation, abort, &transfer).await;
        assert_eq!(
            env.f.store.file_binding(&id).await.unwrap().unwrap(),
            before.entry.binding
        );
        env.f.publication.publish(proof).await.unwrap();
        let after = env.reads.resolve(&env.f.actor, 1002, &id).await.unwrap();
        assert_eq!(after.entry.binding.id, id);
        assert_eq!(
            after.entry.binding.logical_path,
            before.entry.binding.logical_path
        );
        let path = env
            .storage
            .committed_root
            .join(after.view.owner.location.unwrap().relative_directory)
            .join("original ü");
        assert_eq!(
            fs::read(path).unwrap(),
            if abort {
                b"before".as_slice()
            } else {
                b"after replacement".as_slice()
            }
        );
        if abort {
            assert_eq!(after.entry.binding, before.entry.binding);
        } else {
            assert_ne!(
                after.entry.binding.object_key,
                before.entry.binding.object_key
            );
            assert_ne!(after.entry.revision, before.entry.revision);
            assert_eq!(
                env.f
                    .store
                    .transfer_published_resources(&env.f.actor, &transfer.id)
                    .await
                    .unwrap()
                    .unwrap()[0]
                    .id,
                id
            );
        }
        env.close().await;
    }
}
