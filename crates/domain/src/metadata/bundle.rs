//! Declarative bundle parsing. This type carries no approval or activation authority.
//!
//! The caller injects the shared contract validator, keeping schema machinery and
//! deployment discovery outside the domain. Semantic/catalog checks follow parsing.

pub use super::bundle_types::*;
use serde::{Deserialize, Serialize};

/// A required nullable field; absence and explicit null remain distinct.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Nullable<T> {
    Value(T),
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleError {
    TooLarge,
    Contract,
    Shape,
}

/// Boundary port: validate the exact JSON against model-bundle.schema.json,
/// including formats, duplicate keys and unknown fields. Implementations must
/// return an error when the shared validator is unavailable.
pub trait BundleSchemaValidator {
    fn validate(&self, document: &str) -> Result<(), BundleError>;
}

impl ModelBundle {
    pub fn parse(
        document: &str,
        validator: &impl BundleSchemaValidator,
    ) -> Result<Self, BundleError> {
        if document.len() > 64 * 1024 * 1024 {
            return Err(BundleError::TooLarge);
        }
        validator.validate(document)?;
        serde_json::from_str(document).map_err(|_| BundleError::Shape)
    }
}
