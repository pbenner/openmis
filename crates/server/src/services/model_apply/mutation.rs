use super::*;
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
    model_activation::{ActivationIntent, ActivationResult, model_id},
};
use openmis_domain::metadata::preview_record::ModelPreview;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) struct ModelMutation<P, S> {
    services: ModelApplyServices<P, S>,
    request: OperationRequest,
    slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    preview: Option<ModelPreview>,
    source: Option<Arc<ResolvedSource>>,
    plan: Option<PlannedModel>,
    result: Option<ActivationResult>,
}
impl<P, S> ModelMutation<P, S> {
    pub(super) fn new(
        services: ModelApplyServices<P, S>,
        request: OperationRequest,
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    ) -> Self {
        Self {
            services,
            request,
            slot,
            preview: None,
            source: None,
            plan: None,
            result: None,
        }
    }
}
impl<P: ModelPolicy + 'static, S: SourceReviewer + 'static> Mutation for ModelMutation<P, S> {
    fn databases(&self) -> Vec<String> {
        vec![self.services.inner.settings.main_resource.clone()]
    }
    fn receipt_authorization(&self) -> Option<Value> {
        Some(json!({"kind":"model_administration"}))
    }
    async fn validate(
        &mut self,
        validation: &mut Validation,
    ) -> Result<MutationPlan, CoordinatorError> {
        let request = &self.request;
        if request.identity.operation_id != "apply_model_preview"
            || request.identity.payload.to_string().len() > 16 * 1024
            || request.identity.preconditions.len() != 1
        {
            return Err(CoordinatorError::Invalid);
        }
        let input = dto::ApplyModelPreviewRequest::from_json(&request.identity.payload.to_string())
            .map_err(|_| CoordinatorError::Invalid)?;
        let preview = self
            .services
            .inner
            .control
            .model_preview(&request.identity.target)
            .await
            .map_err(control)?;
        if preview.input.actor != request.principal
            || request.identity.preconditions.get(&preview.id) != Some(&preview.revision)
            || preview.input.assessment.native_revision != input.expected_model_revision.0
            || preview.input.bundle_revision != input.bundle_revision
            || preview.input.expires_at_unix_micros <= chrono::Utc::now().timestamp_micros()
            || !preview.input.assessment.can_apply()
        {
            return Err(CoordinatorError::Precondition);
        }
        let source = self.services.source(&preview).await?;
        let policy = self.services.inner.policy.clone();
        let prepared = source.clone();
        let slot = self.slot.clone();
        let desired = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            policy.prepare(&prepared)
        })
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
        .map_err(policy_error)?;
        if desired != preview.input.desired
            || self
                .services
                .inner
                .control
                .model_scope(&preview.input.package_id, &preview.input.generation)
                .await
                .map_err(control)?
                != preview.input.scope
        {
            return Err(CoordinatorError::Precondition);
        }
        let writer = ModelWriter::new(
            self.services.inner.access.clone(),
            self.services.inner.settings.max_native_bytes,
        )
        .map_err(failure)?;
        let plan = writer
            .validate_in(
                validation.connection(&self.services.inner.settings.main_resource)?,
                &request.principal,
                &input.expected_model_revision.0,
                desired,
                preview.input.scope.definitions.clone(),
            )
            .await
            .map_err(failure)?;
        if plan.assessment() != &preview.input.assessment {
            return Err(CoordinatorError::Precondition);
        }
        let response = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets: vec![
                "native:definitions".into(),
                model_id(&preview.input.package_id, &preview.input.generation),
            ],
            storage_trees: Default::default(),
            publication_scopes: [
                "native:definitions",
                "records:objects",
                "records:collections",
                "records:datasets",
                "models:catalog",
                "models:applications",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            storage: BTreeMap::new(),
        };
        self.source = Some(source);
        self.plan = Some(plan);
        self.preview = Some(preview);
        Ok(response)
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let preview = self.preview.as_ref().ok_or(CoordinatorError::Invalid)?;
        let source = self.source.as_ref().ok_or(CoordinatorError::Invalid)?;
        let id = writes.operation_id().to_owned();
        let artifact = if source.catalog_release().reviewed_origin().is_some() {
            Some(
                String::from_utf8(
                    openmis_domain::proposal::canonical_bundle(source.bundle())
                        .map_err(|_| CoordinatorError::Invalid)?,
                )
                .map_err(|_| CoordinatorError::Invalid)?,
            )
        } else {
            None
        };
        self.services
            .inner
            .control
            .stage_model_activation(
                &id,
                writes.epoch(),
                ActivationIntent {
                    preview_id: preview.id.clone(),
                    preview_revision: preview.revision.clone(),
                    catalog_release: source.catalog_release().clone(),
                },
                artifact.as_deref(),
            )
            .await
            .map_err(control)?;
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply_in(
            writes.connection(&self.services.inner.settings.main_resource)?,
            &format!("OpenMIS metadata application {id}"),
        )
        .await
        .map_err(failure)?;
        let latest = self.services.source(preview).await?;
        if latest.repositories() != source.repositories()
            || latest.catalog_release() != source.catalog_release()
        {
            return Err(CoordinatorError::Precondition);
        }
        let native_revision = plan
            .native_revision()
            .ok_or(CoordinatorError::Invalid)?
            .to_owned();
        let applied_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
        let mut evidence = Vec::new();
        for fact in latest.review_evidence() {
            let verified = chrono::DateTime::from_timestamp_micros(
                fact.verified_at_unix_micros
                    .ok_or(CoordinatorError::Invalid)?,
            )
            .ok_or(CoordinatorError::Invalid)?
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
            let mut value = serde_json::to_value(fact).map_err(|_| CoordinatorError::Invalid)?;
            let object = value.as_object_mut().ok_or(CoordinatorError::Invalid)?;
            object.remove("verified_at_unix_micros");
            object.insert("verified_at".into(), json!(verified));
            evidence.push(value);
        }
        let application = json!({"id":id,"operation_id":id,"preview_id":preview.id,"actor_id":self.request.principal,"model_id":model_id(&preview.input.package_id,&preview.input.generation),"source_revision":preview.input.bundle_revision,"model_revision":native_revision,"applied_at":applied_at,"source":preview.input.source,"review_evidence":evidence});
        let body = dto::OperationResult::from_json(
            &json!({"kind":"model_application","value":application}).to_string(),
        )
        .map_err(|_| CoordinatorError::Invalid)?
        .to_json()
        .map_err(|_| CoordinatorError::Invalid)?;
        let identity = json!({"kind":"model_application","id":id,"revision":native_revision});
        self.result = Some(ActivationResult {
            native_revision,
            applied_at,
            review_evidence: latest.review_evidence().to_vec(),
            evidence_valid_until: latest.fresh_until(),
            result_body: body.clone(),
            result_identity: identity.clone(),
        });
        self.source = Some(latest);
        Ok(CommitResult { body, identity })
    }
    async fn before_prepare(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        let preview = self.preview.as_ref().ok_or(CoordinatorError::Invalid)?;
        let latest = self.services.source(preview).await?;
        let prior = self.source.as_ref().ok_or(CoordinatorError::Invalid)?;
        if latest.repositories() != prior.repositories()
            || latest.catalog_release() != prior.catalog_release()
        {
            return Err(CoordinatorError::Precondition);
        }
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(
                writes.connection(&self.services.inner.settings.main_resource)?,
                &self.services.inner.access,
            )
            .await
            .map_err(failure)?;
        // Retain the receipt's earlier, conservative freshness deadline. A new
        // observation cannot silently extend the validity of recorded evidence.
        self.services
            .inner
            .control
            .seal_model_activation(
                writes.operation_id(),
                writes.epoch(),
                self.result
                    .as_ref()
                    .ok_or(CoordinatorError::Invalid)?
                    .clone(),
            )
            .await
            .map_err(control)
    }
}
