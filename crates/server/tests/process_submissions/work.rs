//! Controlled coordinator participant: these tests certify the control journal,
//! not native SQL or browser compatibility (the latter belongs to US3 acceptance).
use openmis_coordination::{
    control::ControlStore,
    coordinator::{
        CommitResult, CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint,
        Mutation, MutationPlan, ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::Outcome,
    process_submission::SubmissionIntent,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};
pub struct Work {
    pub store: ControlStore,
    pub intent: SubmissionIntent,
    pub stage: bool,
    pub mismatched_result: bool,
    pub change_before_decision: bool,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        vec!["fixture".into()]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        Ok(MutationPlan {
            allocated_ids: vec![self.intent.entity_id.clone()],
            targets: vec![format!("fixture-record:{}", self.intent.entity_id)],
            storage_trees: Default::default(),
            publication_scopes: vec!["fixture:guided-records".into()],
            storage: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        sqlx::query("INSERT INTO public.guidance_counter(id) VALUES($1)")
            .bind(&self.intent.entity_id)
            .execute(writes.connection("fixture")?)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if self.stage {
            self.store
                .stage_process_submission(writes.operation_id(), writes.epoch(), &self.intent)
                .await
                .map_err(|_| CoordinatorError::Invalid)?;
        }
        let revision = if self.mismatched_result {
            "unexpected-revision"
        } else {
            &self.intent.entity_revision
        };
        Ok(CommitResult{body:json!({"kind":"entity","value":{"kind":"objects","id":self.intent.entity_id,"revision":revision,"type_code":self.intent.context.binding.type_code}}).to_string(),identity:json!({"kind":"entity","id":self.intent.entity_id,"revision":revision})})
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.change_before_decision {
            super::support::change_head(&self.store, &self.intent.context.process_id).await;
        }
        Ok(())
    }
}
pub struct Verifier(pub sqlx::PgPool);
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.outcome == Outcome::Commit && (v.result_body.is_none() || v.result_identity.is_none())
        {
            return Err(CoordinatorError::Verification);
        }
        if v.outcome == Outcome::Commit {
            let id = v
                .result_identity
                .and_then(|v| v.get("id"))
                .and_then(serde_json::Value::as_str)
                .ok_or(CoordinatorError::Verification)?;
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM public.guidance_counter WHERE id=$1)",
            )
            .bind(id)
            .fetch_one(&self.0)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
            if !found {
                return Err(CoordinatorError::Verification);
            }
        }
        Ok(())
    }
}
pub struct Interrupt(pub AtomicBool);
impl CoordinatorObserver for Interrupt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::DecisionCommitted
            && self.0.swap(false, Ordering::SeqCst)
        {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
