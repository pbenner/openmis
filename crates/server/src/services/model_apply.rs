//! Approved preview activation through native participants and durable source
//! checks. HTTP callers supply only preview identity and conditional revisions.
mod dispatch;
mod mutation;
mod verification;
use super::{
    model_preview::{Error as PreviewError, ModelPolicy},
    model_source::{self, ResolvedSource},
    native::{failure, read_failure},
};
use crate::review::verifier::{ReviewError, SourceReviewer, Verifier};
pub use dispatch::ModelApplyDispatcher;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    model_inspection::ModelInspector,
    model_mutations::{ModelWriter, PlannedModel},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    coordinator::{Coordinator, CoordinatorError, Execution},
    jobs::JobClaim,
    management::ManagementError,
    operation::OperationRequest,
    publication::Publication,
};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct ModelApplySettings {
    pub main_resource: String,
    pub max_native_bytes: usize,
    pub deadline: Duration,
    pub max_concurrent: usize,
}
struct Services<P, S> {
    control: ControlStore,
    pool: PgPool,
    access: AccessDirectory,
    inspector: ModelInspector<Publication>,
    publication: Publication,
    policy: Arc<P>,
    verifier: Verifier<S>,
    settings: ModelApplySettings,
    budget: Arc<tokio::sync::Semaphore>,
}
pub struct ModelApplyServices<P, S> {
    inner: Arc<Services<P, S>>,
}
impl<P, S> Clone for ModelApplyServices<P, S> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}
fn control(e: ManagementError) -> CoordinatorError {
    match e {
        ManagementError::Invalid => CoordinatorError::Invalid,
        ManagementError::NotFound => CoordinatorError::Business("not_found".into()),
        ManagementError::Precondition => CoordinatorError::Precondition,
        ManagementError::Conflict => CoordinatorError::Conflict,
        ManagementError::Capacity => CoordinatorError::Busy,
        ManagementError::Unavailable => CoordinatorError::Unavailable,
    }
}
fn policy_error(e: PreviewError) -> CoordinatorError {
    match e {
        PreviewError::Invalid => CoordinatorError::Invalid,
        PreviewError::NotFound => CoordinatorError::Business("not_found".into()),
        PreviewError::Precondition | PreviewError::Expired => CoordinatorError::Precondition,
        PreviewError::Conflict => CoordinatorError::Conflict,
        PreviewError::Capacity => CoordinatorError::Busy,
        PreviewError::Unavailable => CoordinatorError::Unavailable,
        PreviewError::SourceRejected => {
            CoordinatorError::Business("source_approval_required".into())
        }
    }
}
fn source_error(e: ReviewError) -> CoordinatorError {
    match e {
        ReviewError::Unavailable | ReviewError::Configuration => CoordinatorError::Unavailable,
        ReviewError::Capacity => CoordinatorError::Busy,
        ReviewError::Stale => CoordinatorError::Precondition,
        _ => CoordinatorError::Business("source_approval_required".into()),
    }
}
impl<P: ModelPolicy + 'static, S: SourceReviewer + 'static> ModelApplyServices<P, S> {
    pub fn new(
        control: ControlStore,
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        policy: P,
        verifier: Verifier<S>,
        settings: ModelApplySettings,
    ) -> Result<Self, CoordinatorError> {
        if settings.main_resource.is_empty()
            || settings.main_resource.len() > 128
            || !settings
                .main_resource
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(300)
            || !(1..=16).contains(&settings.max_concurrent)
        {
            return Err(CoordinatorError::Invalid);
        }
        ModelWriter::new(access.clone(), settings.max_native_bytes).map_err(failure)?;
        let inspector = ModelInspector::new(
            pool.clone(),
            access.clone(),
            publication.clone(),
            settings.max_native_bytes,
            settings.deadline.min(Duration::from_secs(60)),
        )
        .map_err(read_failure)?;
        Ok(Self {
            inner: Arc::new(Services {
                control,
                pool,
                access,
                inspector,
                publication,
                policy: Arc::new(policy),
                verifier,
                budget: Arc::new(tokio::sync::Semaphore::new(settings.max_concurrent)),
                settings,
            }),
        })
    }
    pub async fn authorize(&self, actor: &str) -> Result<(), CoordinatorError> {
        self.inner
            .inspector
            .authorize(actor)
            .await
            .map_err(read_failure)
    }
    async fn source(
        &self,
        p: &openmis_domain::metadata::preview_record::ModelPreview,
    ) -> Result<Arc<ResolvedSource>, CoordinatorError> {
        let selector: dto::ApprovedSchemaSource = serde_json::from_value(
            serde_json::to_value(&p.input.source).map_err(|_| CoordinatorError::Invalid)?,
        )
        .map_err(|_| CoordinatorError::Invalid)?;
        let source = model_source::resolve(&self.inner.control, &self.inner.verifier, &selector)
            .await
            .map_err(source_error)?;
        if source.bundle_revision() != p.input.bundle_revision
            || source.proposal_resource_revision() != p.input.proposal_resource_revision.as_deref()
        {
            return Err(CoordinatorError::Precondition);
        }
        Ok(Arc::new(source))
    }
    pub async fn execute(
        &self,
        coordinator: &Coordinator,
        request: OperationRequest,
    ) -> Result<Execution, CoordinatorError> {
        let slot = Arc::new(
            self.inner
                .budget
                .clone()
                .try_acquire_owned()
                .map_err(|_| CoordinatorError::Busy)?,
        );
        tokio::time::timeout(self.inner.settings.deadline, async {
            self.authorize(&request.principal).await?;
            coordinator
                .execute(
                    request.clone(),
                    mutation::ModelMutation::new(self.clone(), request, slot),
                    self,
                )
                .await
        })
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
    }
    pub async fn execute_job(
        &self,
        coordinator: &Coordinator,
        claim: &JobClaim,
    ) -> Result<Execution, CoordinatorError> {
        let request = claim
            .request()
            .map_err(|_| CoordinatorError::Invalid)?
            .clone();
        let slot = Arc::new(
            self.inner
                .budget
                .clone()
                .try_acquire_owned()
                .map_err(|_| CoordinatorError::Busy)?,
        );
        tokio::time::timeout(self.inner.settings.deadline, async {
            self.authorize(&request.principal).await?;
            coordinator
                .execute_job(
                    claim,
                    mutation::ModelMutation::new(self.clone(), request, slot),
                    self,
                )
                .await
        })
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
    }
}
