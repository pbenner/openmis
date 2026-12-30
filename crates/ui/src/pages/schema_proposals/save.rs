use crate::{
    components::receipt::Mutation,
    proposals,
    transport::{Client, UiError},
};
use openmis_contracts::{dto, values::Presence};
use std::{future::Future, pin::Pin, sync::Arc};
#[derive(Clone)]
pub enum Intent {
    Save {
        prior: Option<Arc<dto::SchemaProposal>>,
        input: Arc<dto::SchemaProposalDraftRequest>,
    },
    Review {
        prior: Arc<dto::SchemaProposal>,
        input: dto::CheckSchemaReviewRequest,
    },
}
impl Mutation for Intent {
    type Output = Arc<dto::SchemaProposal>;
    fn operation(&self) -> &'static str {
        match self {
            Self::Save { prior: None, .. } => "create_schema_proposal",
            Self::Save { .. } => "update_schema_proposal",
            Self::Review { .. } => "check_schema_proposal_review",
        }
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move {
            match intent {
                Self::Save { prior: None, input } => {
                    client.create_schema_proposal(&key, &input).await
                }
                Self::Save {
                    prior: Some(prior),
                    input,
                } => {
                    client
                        .update_schema_proposal(&prior.id.0, &key, &prior.revision.0, &input)
                        .await
                }
                Self::Review { prior, input } => {
                    client
                        .check_schema_proposal_review(&prior.id.0, &key, &prior.revision.0, &input)
                        .await
                }
            }
        })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output> {
        let Presence::Present(dto::OperationResult::SchemaProposal { value }) = &operation.result
        else {
            return None;
        };
        let matches = match self {
            Self::Save { prior, input } => {
                prior.as_ref().is_none_or(|p| p.id == value.id)
                    && proposals::same_draft(value, input)
            }
            Self::Review { prior, .. } => {
                prior.id == value.id
                    && prior.candidate_revision == value.candidate_revision
                    && prior.candidate_digest == value.candidate_digest
                    && prior.base_schema_release_ids == value.base_schema_release_ids
                    && prior.candidate_bundle == value.candidate_bundle
            }
        };
        matches.then(|| Arc::new((**value).clone()))
    }
    fn message(&self, value: &Self::Output) -> String {
        match self {
            Self::Save { .. } => "Metadata proposal saved. Its definitions remain inactive.".into(),
            Self::Review { .. } => format!(
                "Source review check recorded: {}. See the evidence and verification status below. Definitions remain inactive.",
                proposals::state_label(&value.state)
            ),
        }
    }
}
