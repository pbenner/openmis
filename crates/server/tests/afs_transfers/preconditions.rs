use super::*;
use openmis_compatibility::openbis_7_0::records::ReadBarrier;
use openmis_coordination::{
    coordinator::{CoordinatorError, Execution},
    file_extensions::OwnerRef,
    file_identities::FileObservation,
};
use openmis_domain::entities::mutations::RecordClass;

#[tokio::test]
async fn parent_ids_resolve_to_directories_and_stale_replacements_never_enter_admission() {
    let env = setup::Environment::new().await;
    let owner = Owner {
        kind: RecordClass::Object,
        id: env.owner.clone(),
    };
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (initial, request, upload) = env
        .upload("parent-initial", target, &[("folder/existing", b"initial")])
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &initial).await;
    env.f.publication.publish(proof).await.unwrap();
    let file_id = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &initial.id)
        .await
        .unwrap()
        .unwrap()[0]
        .id
        .clone();
    let view = env.reads.observe(&env.f.actor, 1002, &owner).await.unwrap();
    let reference = OwnerRef {
        kind: "objects".into(),
        id: env.owner.clone(),
    };
    let mut scopes = view.owner.publication_scopes.clone();
    scopes.push(reference.scope());
    let permit = env.f.publication.enter(scopes).await.unwrap();
    let tree = view.tree.as_ref().unwrap();
    let physical = format!("{}/folder", tree.root());
    let registered = env
        .f
        .publication
        .observe_file_identities(
            &permit,
            vec![FileObservation {
                owner: reference,
                resource: env.storage.resource.clone(),
                logical_path: "/folder".into(),
                object: env
                    .driver
                    .object_identity(&physical, &tree.entries()[&physical])
                    .await
                    .unwrap(),
            }],
        )
        .await
        .unwrap();
    env.f.publication.finish(permit).await.unwrap();
    let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":registered[0].id});
    let (transfer, request, upload) = env
        .upload(
            "parent-nested",
            target,
            &[("child ü", b"under selected directory")],
        )
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let id = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap()[0]
        .id
        .clone();
    assert_eq!(
        env.reads
            .resolve(&env.f.actor, 1002, &id)
            .await
            .unwrap()
            .entry
            .binding
            .logical_path,
        "/folder/child ü"
    );
    let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":file_id});
    let (_, request, upload) = env
        .upload("invalid-parent", target, &[("child", b"rejected")])
        .await;
    assert!(matches!(
        env.worker.prepare(request.clone(), upload).await,
        Err(CoordinatorError::Precondition)
    ));
    assert!(
        env.f
            .store
            .lookup_operation_request(&request)
            .await
            .unwrap()
            .is_none()
    );
    let original = env
        .reads
        .resolve(&env.f.actor, 1002, &file_id)
        .await
        .unwrap();
    let target = json!({"kind":"entity_file_replacement","file_id":file_id,"expected_revision":original.entry.revision});
    let (_, request, upload) = env
        .upload(
            "stale-replacement",
            target,
            &[("replacement", b"never published")],
        )
        .await;
    fs::write(
        env.storage.committed_root.join(&physical).join("existing"),
        b"external in-place edit",
    )
    .unwrap();
    assert!(matches!(
        env.worker.prepare(request.clone(), upload).await,
        Err(CoordinatorError::Precondition)
    ));
    assert!(
        env.f
            .store
            .lookup_operation_request(&request)
            .await
            .unwrap()
            .is_none()
    );
    env.close().await;
}

#[tokio::test]
async fn resolved_transfer_recovery_refuses_modified_bytes_until_exact_content_is_restored() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request, upload) = env
        .upload(
            "content-verification",
            target,
            &[("file", b"published bytes")],
        )
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &transfer).await;
    let id = proof.operation_id().to_owned();
    let intent = env
        .f
        .store
        .transfer_publication_intent(&id)
        .await
        .unwrap()
        .unwrap();
    let path = env
        .storage
        .committed_root
        .join(intent.verification["paths"][0]["path"].as_str().unwrap());
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, b"corrupted bytes").unwrap();
    assert!(matches!(
        env.coordinator
            .resume_decided(&id, &env.worker)
            .await
            .unwrap(),
        Execution::Pending {
            error: CoordinatorError::UnknownOutcome,
            ..
        }
    ));
    assert!(
        env.f
            .store
            .transfer_published_resources(&env.f.actor, &transfer.id)
            .await
            .unwrap()
            .is_none()
    );
    fs::write(&path, b"published bytes").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let Execution::Resolved(proof) = env
        .coordinator
        .resume_decided(&id, &env.worker)
        .await
        .unwrap()
    else {
        panic!("restored bytes must verify")
    };
    env.f.publication.publish(proof).await.unwrap();
    env.close().await;
}
