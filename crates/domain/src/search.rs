//! Deterministic typed predicates and ordering over canonical, authorized values.
//! This module neither discovers records nor decides who may read them. Adapters
//! normalize dates/instants explicitly; absence remains distinct from null.
mod index;
mod number;
mod predicate;
mod sort;
mod value;

pub use crate::entities::values::Multiplicity;
pub use number::{Number, Real};
pub use predicate::{
    CompiledFilter, Expression, Operand, Operator, Predicate, ValidatedExpression,
};
use serde::{Deserialize, Serialize};
pub use sort::{Direction, SortKey, SortPlan, SortTerm};
use std::{borrow::Cow, collections::BTreeMap};
pub use value::{Kind, Scalar, Value, ValueType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidField,
    UnknownProperty,
    InvalidValue,
    WrongType,
    UnsupportedOperator,
    InvalidExpression,
    TooDeep,
    TooManyNodes,
    InvalidSort,
    InvalidRecord,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid search input: {self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "code",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Field {
    Id,
    Code,
    Name,
    TypeCode,
    Location,
    Property(String),
}
impl Field {
    pub fn name(&self) -> String {
        match self {
            Self::Id => "id".into(),
            Self::Code => "code".into(),
            Self::Name => "name".into(),
            Self::TypeCode => "type_code".into(),
            Self::Location => "location".into(),
            Self::Property(code) => format!("property:{code}"),
        }
    }
    pub fn parse(value: &str) -> Result<Self, Error> {
        Ok(match value {
            "id" => Self::Id,
            "code" => Self::Code,
            "name" => Self::Name,
            "type_code" => Self::TypeCode,
            "location" => Self::Location,
            value => Self::Property(
                value
                    .strip_prefix("property:")
                    .filter(|s| identity(s, 512))
                    .ok_or(Error::InvalidField)?
                    .into(),
            ),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Schema {
    properties: BTreeMap<String, ValueType>,
}
impl Schema {
    pub fn properties(&self) -> &BTreeMap<String, ValueType> {
        &self.properties
    }
    pub fn new(properties: BTreeMap<String, ValueType>) -> Result<Self, Error> {
        if properties
            .iter()
            .any(|(code, value)| !identity(code, 512) || !value.valid_definition())
        {
            return Err(Error::InvalidField);
        }
        Ok(Self { properties })
    }
    pub fn definition(&self, field: &Field) -> Result<ValueType, Error> {
        match field {
            Field::Property(code) => self
                .properties
                .get(code)
                .cloned()
                .ok_or(Error::UnknownProperty),
            _ => Ok(ValueType::single(Kind::Text)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Record {
    pub id: String,
    pub kind: String,
    fields: BTreeMap<Field, Value>,
}
impl Record {
    pub fn fields(&self) -> &BTreeMap<Field, Value> {
        &self.fields
    }
    pub fn new(id: String, kind: String, fields: BTreeMap<Field, Value>) -> Result<Self, Error> {
        if !identity(&id, 1024) || !identity(&kind, 64) || fields.contains_key(&Field::Id) {
            return Err(Error::InvalidRecord);
        }
        Ok(Self { id, kind, fields })
    }
    pub fn value(&self, field: &Field) -> Option<Cow<'_, Value>> {
        match field {
            Field::Id => Some(Cow::Owned(Value::Scalar(Scalar::Text(self.id.clone())))),
            _ => self.fields.get(field).map(Cow::Borrowed),
        }
    }
}

fn identity(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.contains('\0')
}
