use crate::{
    components::receipt::Mutation,
    transport::{Client, UiError},
};
use openmis_contracts::{dto, values::Presence};
use std::{future::Future, pin::Pin, sync::Arc};
#[derive(Clone)]
pub enum Intent {
    Preview(Arc<dto::PreviewModelRequest>),
    Apply(Arc<dto::ModelPreview>),
}
#[derive(Clone)]
pub enum Result {
    Preview(Arc<dto::ModelPreview>),
    Applied(Arc<dto::ModelApplication>),
}
impl Mutation for Intent {
    type Output = Result;
    fn operation(&self) -> &'static str {
        match self {
            Self::Preview(_) => "preview_model",
            Self::Apply(_) => "apply_model_preview",
        }
    }
    fn pending_label(&self) -> &'static str {
        match self {
            Self::Preview(_) => "Preview",
            Self::Apply(_) => "Activation",
        }
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move {
            match intent {
                Self::Preview(input) => client.preview_model(&key, &input).await,
                Self::Apply(preview) => {
                    client
                        .apply_model_preview(
                            &preview.id.0,
                            &key,
                            &preview.revision.0,
                            &dto::ApplyModelPreviewRequest {
                                expected_model_revision: preview.current_model_revision.clone(),
                                bundle_revision: preview.bundle_revision.clone(),
                            },
                        )
                        .await
                }
            }
        })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output> {
        match (self, &operation.result) {
            (
                Self::Preview(input),
                Presence::Present(dto::OperationResult::ModelPreview { value }),
            ) if value.source == input.source
                && value.current_model_revision == input.expected_model_revision =>
            {
                Some(Result::Preview(Arc::new((**value).clone())))
            }
            (
                Self::Apply(preview),
                Presence::Present(dto::OperationResult::ModelApplication { value }),
            ) if value.preview_id == preview.id
                && value.operation_id == operation.id
                && value.source == preview.source
                && value.source_revision == preview.bundle_revision =>
            {
                Some(Result::Applied(Arc::new((**value).clone())))
            }
            _ => None,
        }
    }
    fn message(&self, value: &Self::Output) -> String {
        match value {
            Result::Preview(_) => {
                "Activation preview created. Inspect its changes and blockers before activation."
                    .into()
            }
            Result::Applied(_) => {
                "Metadata activation completed and its application history was recorded.".into()
            }
        }
    }
}
