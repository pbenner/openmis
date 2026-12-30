//! Composition test: captured native bytes and control-only group labels publish
//! in one decision. Public file identity/DTO assembly belongs to the API service.
use super::*;
#[path = "snapshots/views.rs"]
mod views;
pub struct Services {
    pub catalog: Arc<AfsCatalog>,
    pub reads: Arc<openmis_server::services::files::AfsReadServices>,
}
use openmis_coordination::{
    afs::snapshots::{capture, resolve},
    file_extensions::{ExtensionEffect, ExtensionIntent, OwnerRef, SnapshotFile, SnapshotManifest},
    storage_participant::StorageParticipant,
};

struct VerifyGroup<'a> {
    f: &'a model_fixture::Fixture,
    aux: &'a [fixture::Auxiliary],
    driver: &'a StorageParticipant,
    owner: &'a str,
    location: &'a CommittedLocation,
    before: Value,
    messages: i64,
    manifest: SnapshotManifest,
}
async fn catalog(f: &model_fixture::Fixture, owner: &str) -> Value {
    sqlx::query_scalar("SELECT jsonb_build_object('dataset',to_jsonb(d),'physical',to_jsonb(e),'owner',to_jsonb(s)) FROM data_all d JOIN external_data e ON e.id=d.id JOIN samples_all s ON s.id=d.samp_id WHERE d.code=$1").bind(owner).fetch_one(&f.native).await.unwrap()
}
impl ResultVerifier for VerifyGroup<'_> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        assert_eq!(catalog(self.f, self.owner).await, self.before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages")
                .fetch_one(&self.aux[0].pool)
                .await
                .unwrap(),
            self.messages
        );
        assert!(
            !v.operation
                .allocated_ids
                .iter()
                .any(|id| id.starts_with("native-message:"))
        );
        let tree = self
            .driver
            .inspect_tree(&self.location.relative_directory, 64, 65536)
            .await
            .unwrap();
        for entry in &self.manifest.entries {
            let selected = resolve(
                &entry.storage_reference,
                &entry.version,
                &self.location.resource,
                &self.location.relative_directory,
                &tree,
            )
            .unwrap();
            assert_eq!(selected.is_some(), v.outcome == Outcome::Commit);
        }
        assert!(
            self.f
                .store
                .file_snapshot(&self.manifest.id)
                .await
                .unwrap()
                .is_none()
        );
        Ok(())
    }
}
pub async fn run(
    f: &model_fixture::Fixture,
    aux: &[fixture::Auxiliary],
    coordinator: &Coordinator,
    driver: &StorageParticipant,
    services: Services,
    owner: &str,
    location: &CommittedLocation,
) {
    let read_owner = Owner {
        kind: RecordClass::Object,
        id: owner.into(),
    };
    let browse = |parent_id| openmis_server::services::files::AfsBrowse {
        parent_id,
        trashed: false,
        after: None,
        limit: 50,
    };
    let (_, root) = services
        .reads
        .browse(
            &f.actor,
            chrono::Utc::now().timestamp(),
            &read_owner,
            browse(None),
        )
        .await
        .unwrap();
    let folder = root
        .entries
        .iter()
        .find(|e| e.binding.logical_path == "/folder")
        .unwrap();
    let (_, children) = services
        .reads
        .browse(
            &f.actor,
            chrono::Utc::now().timestamp(),
            &read_owner,
            browse(Some(folder.binding.id.clone())),
        )
        .await
        .unwrap();
    let file_id = children
        .entries
        .iter()
        .find(|e| e.binding.logical_path == "/folder/file")
        .unwrap()
        .binding
        .id
        .clone();
    for (index, abort) in [false, false, true].into_iter().enumerate() {
        let group = capture(
            driver,
            owner.into(),
            OwnerTree::capture(driver, location, 64, 65536)
                .await
                .unwrap(),
            vec![LogicalPath::parse("/folder/file").unwrap()],
            1,
            Limits {
                max_entries: 64,
                max_steps: 32,
            },
            |_| Ok(format!("2025_01_01_00_00_00_{index:03}")),
        )
        .await
        .unwrap();
        let manifest = SnapshotManifest {
            id: if index == 0 {
                "captured-group-false".into()
            } else {
                format!("captured-group-{abort}-{index}")
            },
            owner: OwnerRef {
                kind: "objects".into(),
                id: owner.into(),
            },
            label: "Before analysis ü".into(),
            entries: group
                .entries
                .iter()
                .map(|e| SnapshotFile {
                    logical_path: e.logical_path.as_str().into(),
                    file_id: file_id.clone(),
                    version: e.version().unwrap(),
                    size_bytes: e.size_bytes(),
                    storage_reference: e.storage_reference().unwrap(),
                })
                .collect(),
        };
        let intent = ExtensionIntent {
            result_body: json!({"kind":"snapshot","value":{"id":manifest.id,"revision":manifest.id,"owner":manifest.owner,"label":manifest.label,"created":{"actor_id":f.actor,"at":null},"file_count":"1"}}).to_string(),
            result_identity: json!({"kind":"snapshot","id":manifest.id}), effect: ExtensionEffect::Snapshot(manifest.clone()),
        };
        let request = OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: format!("snapshot-publication-{index}"),
            identity: RequestIdentity {
                operation_id: "create_snapshot".into(),
                target: manifest.owner.scope(),
                payload: json!({"label":manifest.label}),
                preconditions: BTreeMap::new(),
            },
        };
        let verify = VerifyGroup {
            f,
            aux,
            driver,
            owner,
            location,
            before: catalog(f, owner).await,
            messages: sqlx::query_scalar("SELECT count(*) FROM messages")
                .fetch_one(&aux[0].pool)
                .await
                .unwrap(),
            manifest: manifest.clone(),
        };
        let work = mutation::Work {
            catalog: services.catalog.clone(),
            actor: f.actor.clone(),
            owner: Owner {
                kind: RecordClass::Object,
                id: owner.into(),
            },
            location: location.clone(),
            sources: Vec::new(),
            storage: Some(group.publication),
            plan: None,
            expire: abort,
            extension: Some((f.store.clone(), intent)),
        };
        let Execution::Resolved(proof) = coordinator
            .execute(request.clone(), work, &verify)
            .await
            .unwrap()
        else {
            panic!("group must resolve")
        };
        assert!(f.store.file_snapshot(&manifest.id).await.unwrap().is_none());
        let receipt = f.publication.publish(proof).await.unwrap();
        assert_eq!(f.store.participants(&receipt.id, 1).await.unwrap().len(), 4);
        let saved = f.store.file_snapshot(&manifest.id).await.unwrap();
        if abort {
            assert_eq!(receipt.state, OperationState::Failed);
            assert!(saved.is_none());
        } else {
            assert_eq!(receipt.state, OperationState::Completed);
            let saved = saved.unwrap();
            assert_eq!(saved.manifest, manifest);
            assert_eq!(saved.actor_id, f.actor);
            let result: Value =
                serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
            assert_eq!(result["value"]["created"]["actor_id"], saved.actor_id);
            assert_eq!(result["value"]["created"]["at"], saved.at);
            assert_eq!(result["value"]["revision"], saved.revision);
            assert!(
                !receipt
                    .result_body
                    .as_ref()
                    .unwrap()
                    .contains("storage_reference")
            );
        }
        assert!(matches!(
            coordinator
                .execute(request, ReplayOnly, &verify)
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
    }
    views::run(f, services.reads, owner).await;
}
