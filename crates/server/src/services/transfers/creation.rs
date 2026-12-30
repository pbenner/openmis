use super::*;
use openmis_coordination::{
    management::{ManagementError, ManagementResult},
    operation::{Admission, OperationRequest},
};
use serde_json::json;

pub(super) fn management_error(e: ManagementError) -> Error {
    match e {
        ManagementError::Conflict => Error::Conflict,
        ManagementError::Invalid => Error::Invalid,
        ManagementError::Capacity => Error::Capacity,
        ManagementError::NotFound => Error::NotFound,
        ManagementError::Precondition => Error::Precondition,
        _ => Error::Unavailable,
    }
}
impl<A: TransferAccess> TransferServices<A> {
    pub async fn create_operation(
        &self,
        request: OperationRequest,
        now: i64,
    ) -> Result<Admission, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let input =
                dto::CreateTransferRequest::from_json(&request.identity.payload.to_string())
                    .map_err(|_| Error::Invalid)?;
            let files = manifest(&input, self.settings.limits)?;
            if request.identity.operation_id != "create_transfer"
                || request.identity.target != "transfers"
                || !request.identity.preconditions.is_empty()
            {
                return Err(Error::Invalid);
            }
            if let Some(operation) = self
                .control
                .management_replay(&request)
                .await
                .map_err(management_error)?
            {
                let transfer = self
                    .control
                    .transfer_by_key(&request.principal, &request.idempotency_key)
                    .await?
                    .ok_or(Error::Unavailable)?;
                self.access
                    .check_visibility(&request.principal, &transfer, now)
                    .await?;
                return Ok(Admission {
                    operation,
                    replayed: true,
                });
            }
            let target = match self
                .access
                .authorize(&request.principal, &input.target, now)
                .await
            {
                Ok(v) => v,
                Err(error) => {
                    // A concurrent completion can legitimately stale a replacement.
                    if let Some(operation) = self
                        .control
                        .management_replay(&request)
                        .await
                        .map_err(management_error)?
                    {
                        let transfer = self
                            .control
                            .transfer_by_key(&request.principal, &request.idempotency_key)
                            .await?
                            .ok_or(Error::Unavailable)?;
                        self.access
                            .check_visibility(&request.principal, &transfer, now)
                            .await?;
                        return Ok(Admission {
                            operation,
                            replayed: true,
                        });
                    }
                    return Err(error);
                }
            };
            self.control
                .create_transfer_operation(
                    request.clone(),
                    Create {
                        principal: &request.principal,
                        key: &request.idempotency_key,
                        identity: &request.identity.payload,
                        manifest: &files,
                        owner: &target.owner,
                        resource: &target.resource,
                        now,
                        lifetime_seconds: self.settings.lifetime_seconds,
                        epoch: self.settings.epoch,
                        max_pending: self.settings.max_pending,
                    },
                    |record| {
                        let value = representation::transfer(record, None, None)?;
                        let result = dto::OperationResult::from_json(
                            &json!({"kind":"transfer","value":value}).to_string(),
                        )
                        .map_err(|_| Error::Unavailable)?;
                        Ok(ManagementResult {
                            body: result.to_json().map_err(|_| Error::Unavailable)?,
                            identity: json!({"kind":"transfer","id":record.id}),
                        })
                    },
                )
                .await
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
