use crate::generation::Generation;
use openmis_coordination::{
    coordinator::{
        CommitResult, CoordinatorError, Mutation, MutationPlan, ResultVerifier, Validation,
        Verification, WriteSet,
    },
    operation::Outcome,
    storage_participant::StorageChange,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

pub struct Work {
    pub id: String,
    pub storage: Option<StorageChange>,
    pub calls: Arc<AtomicUsize>,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        vec!["postgres-A".into(), "postgres-B".into()]
    }
    async fn validate(
        &mut self,
        validation: &mut Validation,
    ) -> Result<MutationPlan, CoordinatorError> {
        for resource in self.databases() {
            let amount: i64 = sqlx::query_scalar(
                "SELECT amount FROM public.fixture_counter WHERE id=$1 FOR UPDATE",
            )
            .bind(&self.id)
            .fetch_one(validation.connection(&resource)?)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
            if amount != 0 {
                return Err(CoordinatorError::Precondition);
            }
        }
        Ok(MutationPlan {
            allocated_ids: vec![self.id.clone()],
            targets: vec![self.id.clone()],
            storage_trees: Default::default(),
            publication_scopes: vec!["fixture:all".into()],
            storage: BTreeMap::from([(
                "storage-main".into(),
                vec![self.storage.take().ok_or(CoordinatorError::Invalid)?],
            )]),
        })
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        for resource in self.databases() {
            sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
                .bind(&self.id)
                .execute(writes.connection(&resource)?)
                .await
                .map_err(|_| CoordinatorError::Unavailable)?;
        }
        Ok(CommitResult {
            body: json!({"kind":"entity","value":{"id":self.id}}).to_string(),
            identity: json!({"kind":"entity","id":self.id}),
        })
    }
    async fn before_prepare(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        for resource in self.databases() {
            let amount: i64 =
                sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                    .bind(&self.id)
                    .fetch_one(writes.connection(&resource)?)
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?;
            if amount != 1 {
                return Err(CoordinatorError::Precondition);
            }
        }
        Ok(())
    }
}
pub struct Verifier<'a>(pub &'a Generation);
impl ResultVerifier for Verifier<'_> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let commit = v.outcome == Outcome::Commit;
        for suffix in ["A", "B"] {
            if self.0.read(suffix).await != i64::from(commit) {
                return Err(CoordinatorError::Verification);
            }
        }
        let bytes = fs::read(self.0.roots.native.join("existing"))
            .map_err(|_| CoordinatorError::Unavailable)?;
        if bytes
            != if commit {
                b"new".as_slice()
            } else {
                b"original".as_slice()
            }
        {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
