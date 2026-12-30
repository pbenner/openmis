use super::*;
use openmis_coordination::{
    management::ManagementResult,
    operation::{Admission, OperationRequest},
    transfers::{StopError, StopLimits},
};
use serde_json::json;

impl<A: TransferAccess> TransferServices<A> {
    /// A successful receipt means the stop request is durable. Publishing stays
    /// publishing until every native participant has verified ABORT.
    pub async fn cancel(
        &self,
        request: OperationRequest,
        now: i64,
    ) -> Result<Admission, StopError> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let id = request
                .identity
                .target
                .strip_prefix("transfer:")
                .ok_or(Error::Invalid)?;
            let record = self.control.transfer(&request.principal, id).await?;
            self.access
                .check_visibility(&request.principal, &record, now)
                .await?;
            self.control
                .cancel_transfer(
                    request,
                    self.settings.epoch,
                    now,
                    StopLimits {
                        max_request_bytes: 65536,
                        max_result_bytes: 16_777_216,
                    },
                    |record, checksums| {
                        let value = representation::transfer(record, checksums, None)?;
                        let result = dto::OperationResult::from_json(
                            &json!({"kind":"transfer", "value":value}).to_string(),
                        )
                        .map_err(|_| Error::Unavailable)?;
                        Ok(ManagementResult {
                            body: result.to_json().map_err(|_| Error::Unavailable)?,
                            identity: json!({"kind":"transfer", "id":record.id}),
                        })
                    },
                )
                .await
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
