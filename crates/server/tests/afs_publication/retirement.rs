use super::*;
use openmis_coordination::{
    afs::PlannedAfs,
    file_extensions::ExtensionIntent,
    storage_participant::{StorageParticipant, StorageTree},
};

struct Verify<'a> {
    f: &'a model_fixture::Fixture,
    aux: &'a [fixture::Auxiliary],
    driver: &'a StorageParticipant,
    before: StorageTree,
    catalog: Value,
    owner: &'a str,
    messages: i64,
}
async fn catalog(f: &model_fixture::Fixture, owner: &str) -> Value {
    sqlx::query_scalar("SELECT jsonb_build_object('dataset',to_jsonb(d),'physical',to_jsonb(e),'owner',to_jsonb(s)) FROM data_all d JOIN external_data e ON e.id=d.id JOIN samples_all s ON s.id=d.samp_id WHERE d.code=$1").bind(owner).fetch_one(&f.native).await.unwrap()
}
impl ResultVerifier for Verify<'_> {
    async fn verify(&self, _: &Verification<'_>) -> Result<(), CoordinatorError> {
        assert_eq!(
            self.driver
                .inspect_tree(self.before.root(), 64, 65536)
                .await
                .unwrap(),
            self.before
        );
        assert_eq!(catalog(self.f, self.owner).await, self.catalog);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages")
                .fetch_one(&self.aux[0].pool)
                .await
                .unwrap(),
            self.messages
        );
        assert!(
            self.f
                .store
                .file_snapshot("captured-group-false")
                .await
                .unwrap()
                .is_some()
        );
        Ok(())
    }
}
pub async fn run(
    f: &model_fixture::Fixture,
    aux: &[fixture::Auxiliary],
    coordinator: &Coordinator,
    driver: &StorageParticipant,
    catalog_service: Arc<AfsCatalog>,
    owner: &str,
    location: &CommittedLocation,
) {
    let group = f
        .store
        .file_snapshot("captured-group-false")
        .await
        .unwrap()
        .unwrap();
    for abort in [true, false] {
        let intent = ExtensionIntent::delete_snapshot(&group).unwrap();
        let target = intent.effect.target();
        let verify = Verify {
            f,
            aux,
            driver,
            before: driver
                .inspect_tree(&location.relative_directory, 64, 65536)
                .await
                .unwrap(),
            catalog: catalog(f, owner).await,
            owner,
            messages: sqlx::query_scalar("SELECT count(*) FROM messages")
                .fetch_one(&aux[0].pool)
                .await
                .unwrap(),
        };
        let work = mutation::Work {
            catalog: catalog_service.clone(),
            actor: f.actor.clone(),
            owner: Owner {
                kind: RecordClass::Object,
                id: owner.into(),
            },
            location: location.clone(),
            sources: Vec::new(),
            storage: Some(PlannedAfs {
                trees: vec![verify.before.clone()],
                changes: Vec::new(),
            }),
            plan: None,
            expire: abort,
            extension: Some((f.store.clone(), intent)),
        };
        let request = OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: format!("native-snapshot-retirement-{abort}"),
            identity: RequestIdentity {
                operation_id: "delete_snapshot".into(),
                target: target.clone(),
                payload: json!({}),
                preconditions: BTreeMap::from([(target, group.revision.clone())]),
            },
        };
        let Execution::Resolved(proof) = coordinator
            .execute(request.clone(), work, &verify)
            .await
            .unwrap()
        else {
            panic!("retirement resolves")
        };
        let receipt = f.publication.publish(proof).await.unwrap();
        assert_eq!(
            receipt.state,
            if abort {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        assert_eq!(f.store.participants(&receipt.id, 1).await.unwrap().len(), 4);
        assert_eq!(
            f.store
                .file_snapshot(&group.manifest.id)
                .await
                .unwrap()
                .is_some(),
            abort
        );
        assert_eq!(
            driver
                .inspect_tree(verify.before.root(), 64, 65536)
                .await
                .unwrap(),
            verify.before
        );
        assert!(matches!(
            coordinator
                .execute(request, ReplayOnly, &verify)
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
    }
}
