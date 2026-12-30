//! Lossless values independent of transport. Decimal/integer/JSON strings retain
//! native precision. SQL absence is a missing map entry, not an empty string.
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScalarValue {
    /// A native SQL array element can be null; this is never an unset whole property.
    Null,
    Text(String),
    MultilineText(String),
    Integer(String),
    Real(String),
    Boolean(bool),
    Date(String),
    Timestamp(String),
    Hyperlink(String),
    Xml(String),
    Json(String),
    Vocabulary {
        vocabulary_code: String,
        term_code: String,
    },
    Object(String),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Multiplicity {
    Single,
    OrderedArray,
    /// Native multi-reference/vocabulary rows have no ordinal column. Their
    /// membership is preserved and deterministically ordered for presentation.
    UnorderedSet,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyValue {
    pub native_datatype: String,
    pub multiplicity: Multiplicity,
    pub values: Vec<ScalarValue>,
}
pub type Properties = BTreeMap<String, PropertyValue>;
