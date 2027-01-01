//! Shared wire representations for the versioned public OpenMIS contract.

pub mod bundle;
pub mod dto;
pub mod problem;
pub mod process_context;
mod validation;
pub mod values;

pub use validation::{decode, validate};

/// Match a single response media type. A proxy may append parameters, but
/// a comma-joined list of Content-Type values is ambiguous for our clients.
pub fn matches_media_type(value: &str, expected: &str) -> bool {
    !value.contains(',')
        && value.split(';').next().is_some_and(|media| {
            media
                .trim_matches([' ', '\t'])
                .eq_ignore_ascii_case(expected)
        })
}

/// A structural DTO with the shared boundary validation applied in both directions.
/// Direct Serde derives encode structure; use these methods at public boundaries.
pub trait Wire: serde::Serialize + serde::de::DeserializeOwned {
    const SCHEMA: &'static str;

    fn from_json(text: &str) -> Result<Self, problem::WireError> {
        decode(Self::SCHEMA, text)?;
        serde_json::from_str(text).map_err(|_| problem::WireError::new("invalid_shape", ""))
    }

    fn to_json(&self) -> Result<String, problem::WireError> {
        let text = serde_json::to_string(self)
            .map_err(|_| problem::WireError::new("invalid_shape", ""))?;
        decode(Self::SCHEMA, &text)?;
        Ok(text)
    }
}
