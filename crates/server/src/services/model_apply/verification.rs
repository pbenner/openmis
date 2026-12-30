use super::*;
use openmis_compatibility::openbis_7_0::model_inspection::{inspect_in, revision_in};
use openmis_coordination::{
    coordinator::{ResultVerifier, Verification},
    operation::Outcome,
};
impl<P: ModelPolicy + 'static, S: SourceReviewer + 'static> ResultVerifier
    for ModelApplyServices<P, S>
{
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.operation.operation_id != "apply_model_preview" {
            return Err(CoordinatorError::Verification);
        }
        let preview = self
            .inner
            .control
            .model_preview(&v.operation.target)
            .await
            .map_err(control)?;
        let activated = self
            .inner
            .control
            .model_activation(&v.operation.id)
            .await
            .map_err(control)?;
        let expected = match v.outcome {
            Outcome::Abort => preview.input.assessment.native_revision.as_str(),
            Outcome::Commit => {
                let (intent, result) = activated.as_ref().ok_or(CoordinatorError::Verification)?;
                let r = result.as_ref().ok_or(CoordinatorError::Verification)?;
                if intent.preview_id != preview.id
                    || v.result_body != Some(r.result_body.as_str())
                    || v.result_identity != Some(&r.result_identity)
                {
                    return Err(CoordinatorError::Verification);
                }
                r.native_revision.as_str()
            }
        };
        let mut tx = self
            .inner
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if revision_in(&mut tx, self.inner.settings.max_native_bytes)
            .await
            .map_err(read_failure)?
            != expected
        {
            return Err(CoordinatorError::Verification);
        }
        if v.outcome == Outcome::Commit {
            let state = inspect_in(
                &mut tx,
                &preview.input.desired,
                &preview.input.scope.definitions,
                self.inner.settings.max_native_bytes,
            )
            .await
            .map_err(read_failure)?;
            let assessment = openmis_domain::metadata::preview::assess(
                expected,
                &preview.input.desired,
                &preview.input.scope.definitions,
                &state,
            )
            .map_err(|_| CoordinatorError::Verification)?;
            if !assessment.can_apply() || !assessment.no_op() {
                return Err(CoordinatorError::Verification);
            }
        }
        tx.commit().await.map_err(|_| CoordinatorError::Unavailable)
    }
}
