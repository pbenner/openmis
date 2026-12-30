//! A pinned stream may cross its own replacement, never a broader access barrier.
use super::*;
use openmis_compatibility::openbis_7_0::{
    records::{ACCESS_RESOURCE, DEFINITION_RESOURCE},
    storage::StorageError,
};
use openmis_coordination::{file_extensions::OwnerRef, publication::PublicationError};

#[tokio::test]
async fn pinned_replacement_keeps_old_bytes_and_preserves_all_other_barriers() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (initial, request, upload) = env
        .upload(
            "pinned-original",
            target,
            &[("original", b"old pinned bytes"), ("other", b"other bytes")],
        )
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &initial).await;
    env.f.publication.publish(proof).await.unwrap();
    let files = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &initial.id)
        .await
        .unwrap()
        .unwrap();
    let id = files[0].id.clone();
    let before = env.reads.resolve(&env.f.actor, 1002, &id).await.unwrap();
    let mut opened = env
        .reads
        .download_current(&env.f.actor, 1002, &id, None)
        .await
        .unwrap();
    let other = env
        .reads
        .download_current(&env.f.actor, 1002, &files[1].id, None)
        .await
        .unwrap();
    let (transfer, request, upload) = env.upload("pinned-replacement", json!({"kind":"entity_file_replacement","file_id":id,"expected_revision":before.entry.revision}), &[("original", b"replacement")]).await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &transfer).await;
    assert!(matches!(
        env.reads.resolve(&env.f.actor, 1002, &id).await,
        Err(StorageError::Unavailable)
    ));
    env.reads
        .authorize_stream(&env.f.actor, 1002, &opened)
        .await
        .unwrap();
    assert_eq!(
        opened.pinned.read_chunk(0, 64).await.unwrap(),
        b"old pinned bytes"
    );
    assert!(matches!(
        env.reads.authorize_stream(&env.f.actor, 1002, &other).await,
        Err(StorageError::Unavailable)
    ));

    let mut scopes = before.view.owner.publication_scopes.clone();
    scopes.push(before.entry.binding.owner.scope());
    let wrong = OwnerRef {
        kind: "objects".into(),
        id: "different-owner".into(),
    };
    scopes.push(wrong.scope());
    assert!(matches!(
        env.f
            .publication
            .enter_pinned_file(scopes, &id, &wrong)
            .await,
        Err(PublicationError::Unavailable)
    ));
    for resource in [ACCESS_RESOURCE, DEFINITION_RESOURCE] {
        // Isolated control-store fault: even a barrier attached to the allowed
        // replacement must never bypass canonical access or definition guards.
        sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT DO NOTHING")
            .bind(resource).execute(&env.f.admin).await.unwrap();
        sqlx::query(
            "INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES($1,$2)",
        )
        .bind(resource)
        .bind(proof.operation_id())
        .execute(&env.f.admin)
        .await
        .unwrap();
        assert!(matches!(
            env.reads
                .authorize_stream(&env.f.actor, 1002, &opened)
                .await,
            Err(StorageError::Unavailable)
        ));
        sqlx::query(
            "DELETE FROM openmis_control.publication_barrier WHERE resource=$1 AND operation_id=$2",
        )
        .bind(resource)
        .bind(proof.operation_id())
        .execute(&env.f.admin)
        .await
        .unwrap();
    }
    env.reads
        .authorize_stream(&env.f.actor, 1002, &opened)
        .await
        .unwrap();
    env.f.publication.publish(proof).await.unwrap();
    env.reads
        .authorize_stream(&env.f.actor, 1002, &opened)
        .await
        .unwrap();
    assert_eq!(
        opened.pinned.read_chunk(0, 64).await.unwrap(),
        b"old pinned bytes"
    );
    let mut current = env
        .reads
        .download_current(&env.f.actor, 1002, &id, None)
        .await
        .unwrap();
    assert_eq!(
        current.pinned.read_chunk(0, 64).await.unwrap(),
        b"replacement"
    );
    drop((opened, other, current));
    env.close().await;
}
