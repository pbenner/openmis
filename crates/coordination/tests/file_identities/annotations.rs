use super::*;
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, Verification, WriteSet},
    file_extensions::{AnnotationContent, AnnotationUpdate, ExtensionEffect, ExtensionIntent},
};
struct Annotation {
    store: ControlStore,
    binding: FileBinding,
}
impl Mutation for Annotation {
    fn databases(&self) -> Vec<String> {
        vec![]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        Ok(MutationPlan {
            allocated_ids: vec![],
            targets: vec![format!("entity-file:{}", self.binding.id)],
            publication_scopes: vec![self.binding.owner.scope()],
            storage: BTreeMap::new(),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let body =
            json!({"kind":"entity_file","value":{"id":self.binding.id,"owner":self.binding.owner}})
                .to_string();
        let identity = json!({"kind":"entity_file","id":self.binding.id});
        self.store
            .stage_file_extension(
                w.operation_id(),
                w.epoch(),
                &ExtensionIntent {
                    effect: ExtensionEffect::Annotation(AnnotationUpdate {
                        owner: self.binding.owner.clone(),
                        file_id: self.binding.id.clone(),
                        previous_revision: None,
                        content: AnnotationContent {
                            description: "operator note ü".into(),
                            metadata: json!({}),
                        },
                    }),
                    result_body: body.clone(),
                    result_identity: identity.clone(),
                },
            )
            .await
            .map_err(|_| CoordinatorError::Invalid)?;
        Ok(CommitResult { body, identity })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        Ok(())
    }
}
struct NoNativeChange;
impl ResultVerifier for NoNativeChange {
    async fn verify(&self, _: &Verification<'_>) -> Result<(), CoordinatorError> {
        Ok(())
    }
}
pub async fn annotate(f: &fixture::Fixture, binding: &FileBinding) {
    let request = OperationRequest {
        principal: "identity-fixture".into(),
        idempotency_key: format!("annotation:{}", binding.id),
        identity: RequestIdentity {
            operation_id: "update_entity_file".into(),
            target: format!("entity-file:{}", binding.id),
            payload: json!({"description":"operator note ü"}),
            preconditions: BTreeMap::new(),
        },
    };
    let Execution::Resolved(proof) = f
        .coordinator(None)
        .await
        .execute(
            request,
            Annotation {
                store: f.db.store.clone(),
                binding: binding.clone(),
            },
            &NoNativeChange,
        )
        .await
        .unwrap()
    else {
        panic!("Annotation resolved")
    };
    let result = f.publication.publish(proof).await.unwrap();
    assert_eq!(result.state, OperationState::Completed);
}
