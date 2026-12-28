//! Lossless optional/null values and opaque HTTP revision preconditions.

use crate::problem::WireError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use crate::dto::{
    DecimalString, IntegerString, JsonText, PropertyValue, RealString, ScalarValue, Timestamp,
    UnsignedString,
};

/// Required nullable field. Missing remains a deserialization error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Nullable<T> {
    Value(T),
    Null,
}

/// Optional field: `Presence<Nullable<T>>` has distinct missing, null and value states.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Presence<T> {
    #[default]
    Missing,
    Present(T),
}

impl<T> Presence<T> {
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }
}

impl<T: Serialize> Serialize for Presence<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Present(value) => value.serialize(serializer),
            Self::Missing => Err(serde::ser::Error::custom("Missing field must be omitted")),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Presence<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::Present)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrongEtag(String);

impl StrongEtag {
    pub fn parse(header: &str) -> Result<Self, WireError> {
        let revision = header
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or_else(|| WireError::new("invalid_strong_etag", "If-Match"))?;
        if !revision
            .bytes()
            .all(|byte| byte == 0x21 || (0x23..=0x7e).contains(&byte) || byte >= 0x80)
        {
            return Err(WireError::new("invalid_strong_etag", "If-Match"));
        }
        Ok(Self(revision.into()))
    }

    pub fn from_revision(revision: &str) -> Result<Self, WireError> {
        Self::parse(&format!("\"{revision}\""))
    }

    pub fn revision(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for StrongEtag {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "\"{}\"", self.0)
    }
}
