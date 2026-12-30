use super::*;
use openmis_coordination::coordinator::{
    CommitResult, Mutation, MutationPlan, Validation, Verification, WriteSet,
};
pub struct Work {
    pub store: ControlStore,
    pub change: BindingChange,
    pub storage: Option<StorageChange>,
    pub abort: bool,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        vec![]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let binding = self
            .change
            .after
            .as_ref()
            .or(self.change.before.as_ref())
            .unwrap();
        let mut scopes =
            vec![openmis_compatibility::openbis_7_0::storage::storage_resource(&binding.resource)];
        scopes.extend(
            self.change
                .before
                .iter()
                .chain(self.change.after.iter())
                .map(|b| b.owner.scope()),
        );
        Ok(MutationPlan {
            allocated_ids: if self.change.before.is_none() {
                vec![binding.id.clone()]
            } else {
                vec![]
            },
            targets: vec![format!("entity-file:{}", binding.id)],
            publication_scopes: scopes,
            storage: BTreeMap::from([(
                binding.resource.clone(),
                vec![self.storage.take().unwrap()],
            )]),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        for _ in 0..2 {
            self.store
                .stage_file_bindings(
                    w.operation_id(),
                    w.epoch(),
                    std::slice::from_ref(&self.change),
                )
                .await
                .map_err(|_| CoordinatorError::Precondition)?;
        }
        if let Some(after) = &self.change.after {
            let mut changed = self.change.clone();
            changed.after.as_mut().unwrap().logical_path =
                format!("{}/changed", after.logical_path);
            assert_eq!(
                self.store
                    .stage_file_bindings(w.operation_id(), w.epoch(), &[changed])
                    .await
                    .unwrap_err(),
                openmis_coordination::management::ManagementError::Conflict
            );
        }
        let id = &self
            .change
            .after
            .as_ref()
            .or(self.change.before.as_ref())
            .unwrap()
            .id;
        Ok(CommitResult {
            body: json!({"kind":"entity_file","value":{"id":id}}).to_string(),
            identity: json!({"kind":"entity_file","id":id}),
        })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.abort {
            Err(CoordinatorError::Business("fixture_abort".into()))
        } else {
            Ok(())
        }
    }
}
pub struct Verified {
    pub storage: StorageParticipant,
    pub path: String,
    pub before: Option<openmis_coordination::storage_participant::ObjectIdentity>,
    pub after: Option<openmis_coordination::storage_participant::ObjectIdentity>,
}
impl ResultVerifier for Verified {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        self.storage
            .verify_publication(&v.operation.id, v.operation.owner_epoch, v.outcome)
            .await?;
        let expected = if v.outcome == Outcome::Commit {
            &self.after
        } else {
            &self.before
        };
        let actual = if let Some(version) = self.storage.inspect(&self.path).await? {
            Some(self.storage.object_identity(&self.path, &version).await?)
        } else {
            None
        };
        if actual != *expected {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
pub struct Interrupt;
impl openmis_coordination::coordinator::CoordinatorObserver for Interrupt {
    fn reached(
        &self,
        e: &openmis_coordination::coordinator::CoordinatorEvent<'_>,
    ) -> Result<(), CoordinatorError> {
        if e.point == openmis_coordination::coordinator::CoordinatorPoint::DecisionCommitted {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
pub fn request(change: &BindingChange, name: &str) -> OperationRequest {
    let binding = change.after.as_ref().or(change.before.as_ref()).unwrap();
    OperationRequest {
        principal: "identity-fixture".into(),
        idempotency_key: format!("{}-{name}", binding.id),
        identity: RequestIdentity {
            operation_id: if change.before.is_none() {
                "copy_entity_file"
            } else if change.after.is_none() {
                "purge_entity_file"
            } else {
                "restore_entity_file"
            }
            .into(),
            target: format!("entity-file:{}", binding.id),
            payload: json!({"fixture":name}),
            preconditions: BTreeMap::new(),
        },
    }
}
