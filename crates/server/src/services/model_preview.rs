//! Approved-source-only previews. Source approval, technical validation, native
//! impact, authorization and durable receipt are independent required gates.
mod policy;
mod representation;
use super::model_source::{self, ResolvedSource};
use crate::review::verifier::{SourceReviewer, Verifier};
use openmis_compatibility::openbis_7_0::{
    model_inspection::ModelInspector,
    records::{ReadBarrier, ReadError},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    management::{ManagementAction, ManagementEffect, ManagementError},
    operation::{OperationRecord, OperationRequest},
};
use openmis_domain::metadata::{
    preview::{self, DefinitionKey, NativeState, TargetDefinition},
    preview_record::{ApprovedSource, PreviewInput},
};
pub use policy::{ModelPolicy, RegisteredModelPolicy};
use std::{future::Future, sync::Arc, time::Duration};

type PreviewFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;
/// Object-safe HTTP boundary; implementations still own their configured source
/// verifier, native inspector and bounded semantic policy.
pub trait PreviewApi: Send + Sync {
    fn native_revision<'a>(&'a self, actor: &'a str) -> PreviewFuture<'a, String>;
    fn get<'a>(&'a self, actor: &'a str, id: &'a str) -> PreviewFuture<'a, dto::ModelPreview>;
    fn submit(&self, request: OperationRequest) -> PreviewFuture<'_, OperationRecord>;
}
impl<A: ModelAccess, P: ModelPolicy + 'static, S: SourceReviewer> PreviewApi
    for ModelPreviewServices<A, P, S>
{
    fn native_revision<'a>(&'a self, actor: &'a str) -> PreviewFuture<'a, String> {
        Box::pin(async move {
            let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
            tokio::time::timeout(self.deadline, async {
                self.access.authorize(actor).await?;
                Ok(self.access.inspect(actor, &[], &[]).await?.revision)
            })
            .await
            .map_err(|_| Error::Unavailable)?
        })
    }
    fn get<'a>(&'a self, actor: &'a str, id: &'a str) -> PreviewFuture<'a, dto::ModelPreview> {
        Box::pin(ModelPreviewServices::get(self, actor, id))
    }
    fn submit(&self, request: OperationRequest) -> PreviewFuture<'_, OperationRecord> {
        Box::pin(ModelPreviewServices::submit(self, request))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NotFound,
    Precondition,
    Conflict,
    Unavailable,
    Capacity,
    Expired,
    SourceRejected,
}
impl From<ManagementError> for Error {
    fn from(e: ManagementError) -> Self {
        match e {
            ManagementError::Invalid => Self::Invalid,
            ManagementError::NotFound => Self::NotFound,
            ManagementError::Precondition => Self::Precondition,
            ManagementError::Conflict => Self::Conflict,
            ManagementError::Capacity => Self::Capacity,
            ManagementError::Unavailable => Self::Unavailable,
        }
    }
}
impl From<ReadError> for Error {
    fn from(e: ReadError) -> Self {
        match e {
            ReadError::Invalid => Self::Invalid,
            ReadError::NotFound => Self::NotFound,
            ReadError::Capacity => Self::Capacity,
            ReadError::StaleCursor => Self::Precondition,
            ReadError::Unavailable => Self::Unavailable,
        }
    }
}
/// Application-injected native adapter, never accepted in request bodies.
pub trait ModelAccess: Send + Sync {
    fn authorize(&self, actor: &str) -> impl Future<Output = Result<(), Error>> + Send;
    fn inspect(
        &self,
        actor: &str,
        desired: &[TargetDefinition],
        managed: &[DefinitionKey],
    ) -> impl Future<Output = Result<NativeState, Error>> + Send;
}
impl<B: ReadBarrier> ModelAccess for ModelInspector<B> {
    async fn authorize(&self, actor: &str) -> Result<(), Error> {
        Ok(self.authorize(actor).await?)
    }
    async fn inspect(
        &self,
        actor: &str,
        desired: &[TargetDefinition],
        managed: &[DefinitionKey],
    ) -> Result<NativeState, Error> {
        Ok(self.inspect(actor, desired, managed).await?)
    }
}
pub struct ModelPreviewServices<A, P, S> {
    control: ControlStore,
    access: A,
    policy: Arc<P>,
    verifier: Verifier<S>,
    lifetime: Duration,
    deadline: Duration,
    budget: Arc<tokio::sync::Semaphore>,
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_micros()
}
impl<A: ModelAccess, P: ModelPolicy + 'static, S: SourceReviewer> ModelPreviewServices<A, P, S> {
    pub fn new(
        control: ControlStore,
        access: A,
        policy: P,
        verifier: Verifier<S>,
        lifetime: Duration,
        deadline: Duration,
        max_concurrent: usize,
    ) -> Result<Self, Error> {
        if lifetime.is_zero()
            || lifetime > Duration::from_secs(3600)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
            || !(1..=16).contains(&max_concurrent)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            control,
            access,
            policy: Arc::new(policy),
            verifier,
            lifetime,
            deadline,
            budget: Arc::new(tokio::sync::Semaphore::new(max_concurrent)),
        })
    }
    pub async fn get(&self, actor: &str, id: &str) -> Result<dto::ModelPreview, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            self.access.authorize(actor).await?;
            let record = self.control.model_preview(id).await?;
            if record.input.expires_at_unix_micros <= now() {
                return Err(Error::Expired);
            }
            let value = representation::preview(&record)?;
            self.access.authorize(actor).await?;
            Ok(value)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    pub async fn submit(&self, request: OperationRequest) -> Result<OperationRecord, Error> {
        let slot = Arc::new(
            self.budget
                .clone()
                .try_acquire_owned()
                .map_err(|_| Error::Capacity)?,
        );
        tokio::time::timeout(self.deadline, self.submit_in(request, slot))
            .await
            .map_err(|_| Error::Unavailable)?
    }
    async fn source(&self, source: &dto::ApprovedSchemaSource) -> Result<ResolvedSource, Error> {
        use crate::review::verifier::ReviewError;
        model_source::resolve(&self.control, &self.verifier, source)
            .await
            .map_err(|e| match e {
                ReviewError::Unavailable => Error::Unavailable,
                ReviewError::Capacity => Error::Capacity,
                ReviewError::Stale => Error::Precondition,
                _ => Error::SourceRejected,
            })
    }
    async fn submit_in(
        &self,
        request: OperationRequest,
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<OperationRecord, Error> {
        if request.identity.operation_id != "preview_model"
            || request.identity.target != "model-previews"
            || !request.identity.preconditions.is_empty()
        {
            return Err(Error::Invalid);
        }
        let actor = &request.principal;
        self.access.authorize(actor).await?;
        let payload = request.identity.payload.to_string();
        if payload.len() > 16 * 1024 {
            return Err(Error::Capacity);
        }
        let input = dto::PreviewModelRequest::from_json(&payload).map_err(|_| Error::Invalid)?;
        if let Some(receipt) = self.control.management_replay(&request).await? {
            self.access.authorize(actor).await?;
            return Ok(receipt);
        }
        let started = now();
        let source = Arc::new(self.source(&input.source).await?);
        let scope = self
            .control
            .model_scope(
                &source.bundle().package.id.0,
                &source.bundle().package.generation,
            )
            .await?;
        let policy = self.policy.clone();
        let prepared_source = source.clone();
        let cpu_slot = slot.clone();
        let desired = tokio::task::spawn_blocking(move || {
            let _slot = cpu_slot;
            policy.prepare(&prepared_source)
        })
        .await
        .map_err(|_| Error::Unavailable)??;
        let observed = self
            .access
            .inspect(actor, &desired, &scope.definitions)
            .await?;
        let assessment = preview::assess(
            &input.expected_model_revision.0,
            &desired,
            &scope.definitions,
            &observed,
        )
        .map_err(|e| match e {
            preview::PreviewError::Stale => Error::Precondition,
            preview::PreviewError::Budget => Error::Capacity,
            _ => Error::Unavailable,
        })?;
        // A proposal could have changed, or its review been dismissed, during
        // inspection. Refresh external authority observations before storing.
        let latest = self.source(&input.source).await?;
        if latest.bundle_revision() != source.bundle_revision()
            || latest.proposal_resource_revision() != source.proposal_resource_revision()
            || latest.repositories() != source.repositories()
        {
            return Err(Error::Precondition);
        }
        let source_selector: ApprovedSource = serde_json::from_value(
            serde_json::to_value(&input.source).map_err(|_| Error::Invalid)?,
        )
        .map_err(|_| Error::Invalid)?;
        let record = PreviewInput {
            actor: actor.clone(),
            source: source_selector,
            bundle_revision: source.bundle_revision().into(),
            proposal_resource_revision: source.proposal_resource_revision().map(str::to_owned),
            review_evidence: latest.review_evidence().to_vec(),
            package_id: source.bundle().package.id.0.clone(),
            generation: source.bundle().package.generation.clone(),
            scope,
            desired,
            assessment,
            created_at_unix_micros: started,
            expires_at_unix_micros: started
                .checked_add(i64::try_from(self.lifetime.as_micros()).map_err(|_| Error::Invalid)?)
                .ok_or(Error::Invalid)?,
        };
        self.access.authorize(actor).await?;
        let receipt = self
            .control
            .execute_management(
                request,
                ManagementAction::ModelPreview(Box::new(record)),
                16 * 1024,
                |effect| {
                    let ManagementEffect::ModelPreview(record) = effect else {
                        return Err(ManagementError::Invalid);
                    };
                    representation::result(&record)
                },
            )
            .await?;
        // Like every retry, receipt disclosure requires current authorization.
        self.access.authorize(&receipt.operation.principal).await?;
        Ok(receipt.operation)
    }
}
