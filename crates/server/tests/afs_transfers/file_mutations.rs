use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{
        CommitResult, CoordinatorError, Execution, Mutation, MutationPlan, Validation, WriteSet,
    },
    file_extensions::OwnerRef,
    operation::{OperationRequest, OperationState, RequestIdentity},
};
use openmis_server::services::{entity_files::EntityFileServices, file_mutations::FileMutation};
use std::collections::BTreeMap;

fn request(
    env: &setup::Environment,
    key: &str,
    operation: &str,
    target: String,
    payload: Value,
    revision: Option<&str>,
) -> OperationRequest {
    OperationRequest {
        principal: env.f.actor.clone(),
        idempotency_key: format!("file-worker-test-{key}"),
        identity: RequestIdentity {
            operation_id: operation.into(),
            preconditions: revision
                .map(|r| BTreeMap::from([(target.clone(), r.into())]))
                .unwrap_or_default(),
            target,
            payload,
        },
    }
}
struct Work {
    inner: FileMutation,
    abort: bool,
    expire: Option<String>,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        self.inner.databases()
    }
    fn receipt_authorization(&self) -> Option<Value> {
        self.inner.receipt_authorization()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        self.inner.validate(v).await
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.inner.apply(w).await
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        if let Some(actor) = &self.expire {
            sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1").bind(actor).execute(w.connection("model-native")?).await.map_err(|_| CoordinatorError::Unavailable)?;
        }
        self.inner.before_prepare(w).await?;
        if self.abort {
            Err(CoordinatorError::Precondition)
        } else {
            Ok(())
        }
    }
}
async fn execute(
    env: &setup::Environment,
    request: OperationRequest,
    abort: bool,
    interrupt: bool,
) -> openmis_coordination::operation::OperationRecord {
    let inner = env.file_worker.prepare(request.clone()).await.unwrap();
    env.stop
        .store(interrupt, std::sync::atomic::Ordering::SeqCst);
    let execution = env
        .coordinator
        .execute(
            request,
            Work {
                inner,
                abort,
                expire: None,
            },
            &env.file_worker,
        )
        .await
        .unwrap();
    let proof = match execution {
        Execution::Resolved(proof) => proof,
        Execution::Pending {
            operation_id,
            error,
        } => {
            assert_eq!(error, CoordinatorError::Interrupted);
            let Execution::Resolved(proof) = env
                .coordinator
                .resume_decided(&operation_id, &env.file_worker)
                .await
                .unwrap()
            else {
                panic!("recover decided file mutation")
            };
            proof
        }
        _ => panic!("unexpected file mutation execution"),
    };
    let receipt = env.f.publication.publish(proof).await.unwrap();
    assert_eq!(
        receipt.state,
        if abort {
            OperationState::Failed
        } else {
            OperationState::Completed
        }
    );
    receipt
}
#[tokio::test]
async fn directories_have_exact_recoverable_receipts_and_native_registration() {
    for (abort, interrupt) in [(true, false), (false, true)] {
        let env = setup::Environment::new().await;
        let owner = OwnerRef {
            kind: "objects".into(),
            id: env.owner.clone(),
        };
        let body = json!({"owner":owner,"parent_id":null,"name":"empty ü"});
        let receipt = execute(
            &env,
            request(
                &env,
                "directory",
                "create_directory",
                owner.scope(),
                body,
                None,
            ),
            abort,
            interrupt,
        )
        .await;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&env.owner)
            .fetch_one(&env.f.native)
            .await
            .unwrap();
        assert_eq!(count, i64::from(!abort));
        if !abort {
            let body: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
            dto::OperationResult::from_json(receipt.result_body.as_ref().unwrap()).unwrap();
            let id = body["value"]["id"].as_str().unwrap();
            let api = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
            let actual = api.get(&env.f.actor, 1002, id).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&actual.value.to_json().unwrap()).unwrap(),
                body["value"]
            );
            assert!(body["value"]["modified"]["at"].is_string());
        }
        env.close().await;
    }
}
#[tokio::test]
async fn annotations_and_snapshot_labels_publish_with_exact_receipts_and_retained_versions() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request_upload, upload) = env
        .upload("initial", target, &[("one", b"one"), ("two", b"two")])
        .await;
    let work = env
        .worker
        .prepare(request_upload.clone(), upload)
        .await
        .unwrap();
    let proof = env.execute(request_upload, work, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    let api = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
    let selected = api.get(&env.f.actor, 1002, &resources[0].id).await.unwrap();
    let req = request(
        &env,
        "annotation",
        "update_entity_file",
        format!("entity-file:{}", resources[0].id),
        json!({"description":"Reviewed ü","metadata":"{\"unit\":\"K\"}"}),
        Some(&selected.revision),
    );
    let receipt = execute(&env, req.clone(), false, true).await;
    let body: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    let actual = api.get(&env.f.actor, 1002, &resources[0].id).await.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&actual.value.to_json().unwrap()).unwrap(),
        body["value"]
    );
    assert!(matches!(
        env.file_worker.prepare(req).await,
        Err(CoordinatorError::Precondition)
    ));
    let owner = Owner {
        kind: openmis_domain::entities::mutations::RecordClass::Object,
        id: env.owner.clone(),
    };
    let owner_ref = OwnerRef {
        kind: "objects".into(),
        id: env.owner.clone(),
    };
    let view = env.reads.observe(&env.f.actor, 1002, &owner).await.unwrap();
    let receipt = execute(
        &env,
        request(
            &env,
            "snapshot",
            "create_snapshot",
            owner_ref.scope(),
            json!({"label":"Before changes ü"}),
            Some(&view.revision),
        ),
        false,
        true,
    )
    .await;
    let body: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    let id = body["value"]["id"].as_str().unwrap();
    let snapshot = env.f.store.file_snapshot(id).await.unwrap().unwrap();
    assert_eq!(snapshot.manifest.entries.len(), 2);
    assert_eq!(body["value"]["created"]["at"], snapshot.at);
    let captured = snapshot.manifest.entries[0].clone();
    let receipt = execute(
        &env,
        request(
            &env,
            "retire",
            "delete_snapshot",
            format!("snapshot:{id}"),
            json!({}),
            Some(&snapshot.revision),
        ),
        false,
        true,
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(receipt.result_body.as_ref().unwrap()).unwrap()["value"]["purged"],
        false
    );
    assert!(env.f.store.file_snapshot(id).await.unwrap().is_none());
    let mut download = env
        .reads
        .download_version(
            &env.f.actor,
            1002,
            &captured.file_id,
            Some(&captured.version),
        )
        .await
        .unwrap();
    assert_eq!(download.pinned.read_chunk(0, 10).await.unwrap(), b"one");
    env.close().await;
}

async fn file_value(env: &setup::Environment, id: &str) -> Value {
    let api = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
    serde_json::from_str(
        &api.get(&env.f.actor, 1002, id)
            .await
            .unwrap()
            .value
            .to_json()
            .unwrap(),
    )
    .unwrap()
}
async fn change(
    env: &setup::Environment,
    key: &str,
    operation: &str,
    id: &str,
    payload: Value,
) -> Value {
    let current = file_value(env, id).await;
    let receipt = execute(
        env,
        request(
            env,
            key,
            operation,
            format!("entity-file:{id}"),
            payload,
            current["revision"].as_str(),
        ),
        false,
        true,
    )
    .await;
    let body: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    if body["kind"] == "entity_file" {
        assert_eq!(
            file_value(env, body["value"]["id"].as_str().unwrap()).await,
            body["value"]
        );
    }
    body["value"].clone()
}
#[tokio::test]
async fn recursive_copy_move_trash_restore_and_purge_keep_verified_identities() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request_upload, upload) = env
        .upload(
            "tree-upload",
            target,
            &[("folder/one", b"one"), ("folder/two", b"two")],
        )
        .await;
    let work = env
        .worker
        .prepare(request_upload.clone(), upload)
        .await
        .unwrap();
    let proof = env.execute(request_upload, work, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    let first = env
        .reads
        .resolve(&env.f.actor, 1002, &resources[0].id)
        .await
        .unwrap();
    let directory = first.parent.unwrap().id;
    let destination = |name| json!({"destination_owner":{"kind":"objects","id":env.owner},"destination_parent_id":null,"name":name});
    let copied = change(
        &env,
        "copy-tree",
        "copy_entity_file",
        &directory,
        destination("copied ü"),
    )
    .await;
    assert_ne!(copied["id"], directory);
    let copied_dir = copied["id"].as_str().unwrap();
    let copied_one = env
        .reads
        .resolve_path(
            &env.f.actor,
            1002,
            &Owner {
                kind: openmis_domain::entities::mutations::RecordClass::Object,
                id: env.owner.clone(),
            },
            openmis_domain::files::LogicalPath::parse("/copied ü/one").unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(copied_one.entry.binding.id, resources[0].id);
    change(
        &env,
        "move-tree",
        "move_entity_file",
        &directory,
        destination("moved ü"),
    )
    .await;
    assert_eq!(
        file_value(&env, &resources[0].id).await["logical_path"],
        "/moved ü/one"
    );
    change(
        &env,
        "trash-tree",
        "trash_entity_file",
        &directory,
        json!({}),
    )
    .await;
    assert_eq!(file_value(&env, &resources[0].id).await["state"], "trashed");
    change(
        &env,
        "restore-tree",
        "restore_entity_file",
        &directory,
        json!({}),
    )
    .await;
    assert_eq!(
        file_value(&env, &resources[0].id).await["logical_path"],
        "/moved ü/one"
    );
    change(
        &env,
        "trash-again",
        "trash_entity_file",
        &directory,
        json!({}),
    )
    .await;
    let purged = change(
        &env,
        "purge-tree",
        "purge_entity_file",
        &directory,
        json!({}),
    )
    .await;
    assert_eq!(purged["purged"], true);
    assert!(
        env.f
            .store
            .file_binding(&directory)
            .await
            .unwrap()
            .is_none()
    );
    for resource in &resources {
        assert!(
            env.f
                .store
                .file_binding(&resource.id)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(
        env.f
            .store
            .file_binding(copied_dir)
            .await
            .unwrap()
            .is_some()
    );
    let other: String = sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").fetch_one(&env.f.native).await.unwrap();
    let moved = change(&env, "cross-owner", "move_entity_file", &copied_one.entry.binding.id, json!({"destination_owner":{"kind":"objects","id":other},"destination_parent_id":null,"name":"received"})).await;
    assert_eq!(moved["owner"]["id"], other);
    assert_eq!(moved["logical_path"], "/received");
    env.close().await;
}

#[tokio::test]
async fn trash_directory_merge_returns_surviving_identity_and_tracks_colliding_children() {
    let env = setup::Environment::new().await;
    let mut directories = Vec::new();
    let mut files = Vec::new();
    for (index, bytes) in [b"old".as_slice(), b"new".as_slice()]
        .into_iter()
        .enumerate()
    {
        let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
        let (transfer, request_upload, upload) = env
            .upload(
                &format!("merge-tree-{index}"),
                target,
                &[("folder/value", bytes)],
            )
            .await;
        let work = env
            .worker
            .prepare(request_upload.clone(), upload)
            .await
            .unwrap();
        let proof = env.execute(request_upload, work, false, &transfer).await;
        env.f.publication.publish(proof).await.unwrap();
        let resources = env
            .f
            .store
            .transfer_published_resources(&env.f.actor, &transfer.id)
            .await
            .unwrap()
            .unwrap();
        let selected = env
            .reads
            .resolve(&env.f.actor, 1002, &resources[0].id)
            .await
            .unwrap();
        let directory = selected.parent.unwrap().id;
        directories.push(directory.clone());
        files.push(resources[0].id.clone());
        let value = file_value(&env, &directory).await;
        let receipt = execute(
            &env,
            request(
                &env,
                &format!("trash-merge-{index}"),
                "trash_entity_file",
                format!("entity-file:{directory}"),
                json!({}),
                value["revision"].as_str(),
            ),
            false,
            true,
        )
        .await;
        let body: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
        assert_eq!(body["value"]["id"], directories[0]);
        let mut actual = file_value(&env, &directories[0]).await;
        if index == 1 {
            assert!(body["value"]["modified"]["at"].is_null());
            actual["modified"]["at"] = Value::Null;
        }
        assert_eq!(body["value"], actual);
    }
    assert!(
        env.f
            .store
            .file_binding(&directories[1])
            .await
            .unwrap()
            .is_none()
    );
    let old = file_value(&env, &files[0]).await;
    let new = file_value(&env, &files[1]).await;
    assert!(
        old["logical_path"]
            .as_str()
            .unwrap()
            .starts_with("/.afs.trash/folder/value#")
    );
    assert_eq!(new["logical_path"], "/.afs.trash/folder/value");
    for (id, expected) in files.iter().zip([b"old", b"new"]) {
        let mut downloaded = env
            .reads
            .download_version(&env.f.actor, 1002, id, None)
            .await
            .unwrap();
        assert_eq!(downloaded.pinned.read_chunk(0, 3).await.unwrap(), expected);
    }
    env.close().await;
}

#[tokio::test]
async fn permission_expiry_before_prepare_aborts_annotation_and_native_effects() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request_upload, upload) = env
        .upload("expiry-test", target, &[("file", b"original")])
        .await;
    let work = env
        .worker
        .prepare(request_upload.clone(), upload)
        .await
        .unwrap();
    let proof = env.execute(request_upload, work, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    let id = &resources[0].id;
    let before = file_value(&env, id).await;
    let request = request(
        &env,
        "expiry",
        "update_entity_file",
        format!("entity-file:{id}"),
        json!({"description":"must not publish"}),
        before["revision"].as_str(),
    );
    let inner = env.file_worker.prepare(request.clone()).await.unwrap();
    let Execution::Resolved(proof) = env
        .coordinator
        .execute(
            request,
            Work {
                inner,
                abort: false,
                expire: Some(env.f.actor.clone()),
            },
            &env.file_worker,
        )
        .await
        .unwrap()
    else {
        panic!("permission loss must resolve abort")
    };
    let operation = env.f.publication.publish(proof).await.unwrap();
    assert_eq!(operation.state, OperationState::Failed);
    assert!(operation.result_body.is_none());
    assert_eq!(file_value(&env, id).await, before);
    env.close().await;
}
