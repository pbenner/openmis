//! Named metadata exports; native clients fetch bytes through their scoped API.
use openmis_contracts::{Wire, dto};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MetadataSource {
    SchemaReviewPackage { proposal_id: String },
    ActivatedModel { model_id: String },
}
impl MetadataSource {
    pub fn filename(&self) -> &'static str {
        match self {
            Self::SchemaReviewPackage { .. } => crate::proposals::REVIEW_FILENAME,
            Self::ActivatedModel { .. } => "openmis-activated-model.json",
        }
    }
    pub fn segments(&self) -> [&str; 3] {
        match self {
            Self::SchemaReviewPackage { proposal_id } => {
                ["schema-proposals", proposal_id, "review-package"]
            }
            Self::ActivatedModel { model_id } => ["models", model_id, "bundle"],
        }
    }
    pub fn canonical(&self, json: &str) -> Result<String, crate::transport::UiError> {
        use crate::transport::UiError;
        match self {
            Self::SchemaReviewPackage { proposal_id } => {
                let package =
                    dto::SchemaReviewPackage::from_json(json).map_err(|_| UiError::Protocol)?;
                if package.proposal.id.0 != *proposal_id {
                    return Err(UiError::Protocol);
                }
                package.to_json().map_err(|_| UiError::Protocol)
            }
            Self::ActivatedModel { .. } => dto::ModelBundle::from_json(json)
                .and_then(|bundle| bundle.to_json())
                .map_err(|_| UiError::Protocol),
        }
    }
}
