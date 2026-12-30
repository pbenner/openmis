use super::*;
use crate::services::representation;
use openmis_compatibility::openbis_7_0::records::RecordKind;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{ResultVerifier, Verification},
    operation::Outcome,
};
use serde_json::json;
impl ResultVerifier for DatasetTransferServices {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.operation.operation_id != "finalize_transfer" {
            return Err(CoordinatorError::Verification);
        }
        self.storage
            .verify_publication(&v.operation.id, v.operation.owner_epoch, v.outcome)
            .await?;
        let committed = v.outcome == Outcome::Commit;
        let intent = self
            .control
            .transfer_publication_intent(&v.operation.id)
            .await
            .map_err(transfer_error)?;
        let Some(intent) = intent else {
            return if committed {
                Err(CoordinatorError::Verification)
            } else {
                Ok(())
            };
        };
        if intent.format != FORMAT
            || v.operation.target != format!("transfer:{}", intent.transfer_id)
        {
            return Err(CoordinatorError::Verification);
        }
        let input: VerificationInput = serde_json::from_value(intent.verification)
            .map_err(|_| CoordinatorError::Verification)?;
        let id = input.entity["id"]
            .as_str()
            .ok_or(CoordinatorError::Verification)?;
        let code = input.entity["code"]
            .as_str()
            .ok_or(CoordinatorError::Verification)?;
        let allocations: std::collections::BTreeSet<_> = v
            .operation
            .allocated_ids
            .iter()
            .map(String::as_str)
            .collect();
        let allocated = |value: &str| allocations.contains(value);
        if input.entity["kind"] != "datasets"
            || serde_json::to_value(&intent.resources)
                .map_err(|_| CoordinatorError::Verification)?
                != json!([{"kind":"dataset","id":id}])
            || !allocated(id)
            || !allocated(&format!("native-pathinfo-dataset:{}", input.pathinfo_id))
            || !allocated(&format!("native-message:{}", input.notification_id))
            || !allocated(&format!(
                "native-message-process:{}",
                input.notification_process
            ))
            || input
                .files
                .iter()
                .any(|(id, _, _)| !allocated(&format!("native-pathinfo-file:{id}")))
        {
            return Err(CoordinatorError::Verification);
        }
        let mut main = self
            .native
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *main)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if !input
            .physical
            .verify_in(
                &mut main,
                code,
                &input.datastore,
                &input.location,
                committed,
            )
            .await
            .map_err(failure)?
        {
            return Err(CoordinatorError::Verification);
        }
        if committed {
            let record = self
                .native
                .reader(self.native.publication.verification_barrier(v))?
                .transaction_record(&mut main, &v.operation.principal, RecordKind::Datasets, id)
                .await
                .map_err(read_failure)?;
            let actual = serde_json::to_value(
                representation::entity(&record).map_err(|_| CoordinatorError::Verification)?,
            )
            .map_err(|_| CoordinatorError::Verification)?;
            let contents = |mut v: Value| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("revision");
                }
                v
            };
            if contents(actual) != contents(input.entity.clone()) {
                return Err(CoordinatorError::Verification);
            }
            let body = v.result_body.ok_or(CoordinatorError::Verification)?;
            dto::OperationResult::from_json(body).map_err(|_| CoordinatorError::Verification)?;
            let body: Value =
                serde_json::from_str(body).map_err(|_| CoordinatorError::Verification)?;
            if body["kind"] != "transfer"
                || body["value"]["id"] != intent.transfer_id
                || body["value"]["published_resources"]
                    != serde_json::to_value(&intent.resources)
                        .map_err(|_| CoordinatorError::Verification)?
                || v.result_identity != Some(&json!({"kind":"transfer","id":intent.transfer_id}))
            {
                return Err(CoordinatorError::Verification);
            }
            // Tie the private workflow observation to the exact original native
            // receipt, including its original revision across recovery epochs.
            if let Some(submission) = self
                .control
                .process_submission_intent(&v.operation.id)
                .await
                .map_err(|_| CoordinatorError::Unavailable)?
                && (submission.entity_kind != "datasets"
                    || submission.entity_id != id
                    || input.entity["revision"] != submission.entity_revision
                    || input.entity["type_code"] != submission.context.binding.type_code)
            {
                return Err(CoordinatorError::Verification);
            }
        }
        main.commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let mut pathinfo = self
            .settings
            .pathinfo
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *pathinfo)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if !PathinfoRegistration::verify_in(
            &mut pathinfo,
            &self.settings.pathinfo.identity,
            input.pathinfo_id,
            code,
            &input.location,
            &input.files,
            committed,
        )
        .await
        .map_err(failure)?
        {
            return Err(CoordinatorError::Verification);
        }
        pathinfo
            .commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let messages = self
            .native
            .settings
            .messages
            .as_ref()
            .ok_or(CoordinatorError::Verification)?;
        let mut message = messages
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *message)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if !DatasetCreatedNotification::verify_in(
            &mut message,
            &messages.identity,
            input.notification_id,
            &input.notification_process,
            code,
            committed,
        )
        .await
        .map_err(failure)?
        {
            return Err(CoordinatorError::Verification);
        }
        message
            .commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        Ok(())
    }
}
