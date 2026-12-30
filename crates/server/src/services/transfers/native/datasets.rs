use super::*;
use crate::services::{commands, process_guidance::ProcessGuidance};
use openmis_compatibility::openbis_7_0::{
    behaviors::{self, ValidationRequest},
    definitions,
    records::RecordKind,
};
use openmis_coordination::{
    coordinator::CoordinatorError,
    operation::{OperationRequest, RequestIdentity},
};
use openmis_domain::metadata::definitions::EntityKind;
use std::collections::BTreeMap;

impl NativeTransferAccess {
    pub(super) async fn dataset_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        now: i64,
        target: &dto::TransferTarget,
        owner: &UploadOwner,
    ) -> Result<(), Error> {
        let dto::TransferTarget::DatasetRegistration {
            type_code,
            properties,
            ..
        } = target
        else {
            return Err(Error::Invalid);
        };
        let d = &self.deps.datasets;
        owner
            .dataset_in(c, &d.rules, type_code, &d.datastore, &d.store_uuid)
            .await
            .map_err(native_error)?;
        let definition = definitions::entity_type_in(c, EntityKind::Dataset, type_code)
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::NotFound)?;
        let properties = commands::properties(Some(properties.clone()), &definition.entity)
            .map_err(native_error)?
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect();
        let validated = behaviors::validate_in(
            c,
            &self.deps.access,
            ValidationRequest {
                actor,
                now,
                kind: EntityKind::Dataset,
                type_code,
                values: &properties,
                previous: None,
                supplied: None,
            },
        )
        .await
        .map_err(MutationError::from)
        .map_err(native_error)?;
        let target: serde_json::Value =
            serde_json::from_str(&target.to_json().map_err(|_| Error::Invalid)?)
                .map_err(|_| Error::Invalid)?;
        if let Some(context) = target.get("process_context") {
            let guidance: &ProcessGuidance =
                self.deps.guidance.as_ref().ok_or(Error::Precondition)?;
            let request = OperationRequest {
                principal: actor.into(),
                idempotency_key: "staging-observation".into(),
                identity: RequestIdentity {
                    operation_id: "create_entity".into(),
                    target: "records:datasets".into(),
                    payload: serde_json::json!({"process_context":context}),
                    preconditions: BTreeMap::new(),
                },
            };
            let observation = guidance
                .observe_staging(
                    &request,
                    RecordKind::Datasets,
                    type_code,
                    c,
                    &self.deps.access,
                    now,
                )
                .await
                .map_err(guidance_error)?
                .ok_or(Error::Precondition)?;
            observation
                .recheck_staging(c, &self.deps.access, actor, 8_388_608, now)
                .await
                .map_err(guidance_error)?;
            observation
                .validate_staging(owner.scope(), validated.values())
                .map_err(guidance_error)?;
        }
        Ok(())
    }
}
fn guidance_error(error: CoordinatorError) -> Error {
    match error {
        CoordinatorError::Unavailable => Error::Unavailable,
        CoordinatorError::Busy => Error::Capacity,
        _ => Error::Precondition,
    }
}
