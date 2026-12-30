//! Search values normalize comparison semantics without rewriting native records.
use super::{Error, Multiplicity, Number, Real, identity};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BTreeMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    MultilineText,
    Integer,
    Real,
    Boolean,
    Date,
    Timestamp,
    Hyperlink,
    Xml,
    Json,
    Vocabulary,
    Object,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Scalar {
    /// Only an array element. An entire null property uses Value::Null.
    Null,
    Text(String),
    MultilineText(String),
    Integer(Number),
    Real(Real),
    Boolean(bool),
    /// Proleptic Gregorian days from CE, normalized by the boundary date parser.
    Date(i32),
    /// One normalized UTC instant; offsets are resolved by the boundary parser.
    Timestamp {
        seconds: i64,
        nanos: u32,
    },
    Hyperlink(String),
    Xml(String),
    Json(serde_json::Value),
    Vocabulary {
        vocabulary_code: String,
        term_code: String,
    },
    Object(String),
}
impl Scalar {
    pub fn kind(&self) -> Option<Kind> {
        Some(match self {
            Self::Null => return None,
            Self::Text(_) => Kind::Text,
            Self::MultilineText(_) => Kind::MultilineText,
            Self::Integer(_) => Kind::Integer,
            Self::Real(_) => Kind::Real,
            Self::Boolean(_) => Kind::Boolean,
            Self::Date(_) => Kind::Date,
            Self::Timestamp { .. } => Kind::Timestamp,
            Self::Hyperlink(_) => Kind::Hyperlink,
            Self::Xml(_) => Kind::Xml,
            Self::Json(_) => Kind::Json,
            Self::Vocabulary { .. } => Kind::Vocabulary,
            Self::Object(_) => Kind::Object,
        })
    }
    fn valid(&self) -> Result<(), Error> {
        let valid = match self {
            Self::Integer(n) => n.is_integer(),
            Self::Timestamp { nanos, .. } => *nanos < 1_000_000_000,
            Self::Vocabulary {
                vocabulary_code,
                term_code,
            } => identity(vocabulary_code, 512) && identity(term_code, 512),
            Self::Object(id) => identity(id, 1024),
            Self::Json(value) => {
                json_compare(value, value)?;
                true
            }
            _ => true,
        };
        if valid {
            Ok(())
        } else {
            Err(Error::InvalidValue)
        }
    }
    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(v) | Self::MultilineText(v) | Self::Hyperlink(v) | Self::Xml(v) => Some(v),
            _ => None,
        }
    }
    pub fn compare(&self, other: &Self) -> Result<Ordering, Error> {
        use Scalar::*;
        Ok(match (self, other) {
            (Null, Null) => Ordering::Equal,
            (Null, _) => Ordering::Less,
            (_, Null) => Ordering::Greater,
            (Text(a), Text(b))
            | (MultilineText(a), MultilineText(b))
            | (Hyperlink(a), Hyperlink(b))
            | (Xml(a), Xml(b))
            | (Object(a), Object(b)) => a.cmp(b),
            (Integer(a), Integer(b)) => a.cmp(b),
            (Real(a), Real(b)) => a.cmp(b),
            (Boolean(a), Boolean(b)) => a.cmp(b),
            (Date(a), Date(b)) => a.cmp(b),
            (
                Timestamp {
                    seconds: a,
                    nanos: an,
                },
                Timestamp {
                    seconds: b,
                    nanos: bn,
                },
            ) => (a, an).cmp(&(b, bn)),
            (
                Vocabulary {
                    vocabulary_code: a,
                    term_code: at,
                },
                Vocabulary {
                    vocabulary_code: b,
                    term_code: bt,
                },
            ) => (a, at).cmp(&(b, bt)),
            (Json(a), Json(b)) => json_compare(a, b)?,
            _ => return Err(Error::WrongType),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum Value {
    Null,
    Scalar(Scalar),
    Array {
        element_kind: Kind,
        values: Vec<Scalar>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueType {
    pub kind: Kind,
    pub multiplicity: Multiplicity,
    pub vocabulary: Option<String>,
}
impl ValueType {
    pub fn single(kind: Kind) -> Self {
        Self {
            kind,
            multiplicity: Multiplicity::Single,
            vocabulary: None,
        }
    }
    pub fn array(kind: Kind, multiplicity: Multiplicity) -> Self {
        Self {
            kind,
            multiplicity,
            vocabulary: None,
        }
    }
    pub fn vocabulary(code: String, multiplicity: Multiplicity) -> Self {
        Self {
            kind: Kind::Vocabulary,
            multiplicity,
            vocabulary: Some(code),
        }
    }
    pub(super) fn valid_definition(&self) -> bool {
        match (&self.kind, &self.vocabulary) {
            (Kind::Vocabulary, Some(code)) => identity(code, 512),
            (Kind::Vocabulary, None) | (_, Some(_)) => false,
            _ => true,
        }
    }
    pub fn validate(&self, value: &Value) -> Result<(), Error> {
        match value {
            Value::Null => Ok(()),
            Value::Scalar(s)
                if self.multiplicity == Multiplicity::Single && s.kind() == Some(self.kind) =>
            {
                self.scalar(s)
            }
            Value::Array {
                element_kind,
                values,
            } if self.multiplicity != Multiplicity::Single && *element_kind == self.kind => {
                for s in values {
                    if *s != Scalar::Null {
                        self.scalar(s)?;
                    }
                }
                Ok(())
            }
            _ => Err(Error::WrongType),
        }
    }
    fn scalar(&self, value: &Scalar) -> Result<(), Error> {
        if value.kind() != Some(self.kind) {
            return Err(Error::WrongType);
        }
        if let Scalar::Vocabulary {
            vocabulary_code, ..
        } = value
            && self.vocabulary.as_ref() != Some(vocabulary_code)
        {
            return Err(Error::WrongType);
        }
        value.valid()
    }
    pub(super) fn equal(&self, left: &Value, right: &Value) -> Result<bool, Error> {
        match (left, right) {
            (Value::Null, Value::Null) => Ok(true),
            (Value::Scalar(a), Value::Scalar(b)) => Ok(a.compare(b)? == Ordering::Equal),
            (Value::Array { values: a, .. }, Value::Array { values: b, .. }) => {
                if self.multiplicity == Multiplicity::UnorderedSet {
                    // Sorting references avoids cloning large scalar payloads.
                    let mut a = a.iter().collect::<Vec<_>>();
                    let mut b = b.iter().collect::<Vec<_>>();
                    let mut invalid = false;
                    let mut order = |a: &&Scalar, b: &&Scalar| match a.compare(b) {
                        Ok(v) => v,
                        Err(_) => {
                            invalid = true;
                            Ordering::Equal
                        }
                    };
                    a.sort_by(&mut order);
                    b.sort_by(&mut order);
                    if invalid {
                        return Err(Error::InvalidValue);
                    }
                    a.dedup_by(|a, b| a.compare(b) == Ok(Ordering::Equal));
                    b.dedup_by(|a, b| a.compare(b) == Ok(Ordering::Equal));
                    sequence_equal(&a, &b)
                } else {
                    sequence_equal(&a.iter().collect::<Vec<_>>(), &b.iter().collect::<Vec<_>>())
                }
            }
            _ => Ok(false),
        }
    }
    pub(super) fn ordered_predicate(&self) -> bool {
        self.multiplicity == Multiplicity::Single
            && matches!(
                self.kind,
                Kind::Integer | Kind::Real | Kind::Date | Kind::Timestamp
            )
    }
    pub(super) fn textual(&self) -> bool {
        self.multiplicity == Multiplicity::Single
            && matches!(
                self.kind,
                Kind::Text | Kind::MultilineText | Kind::Hyperlink | Kind::Xml
            )
    }
    pub(super) fn sortable(&self) -> bool {
        // References are redacted per reader; a shared index cannot use their
        // unredacted target IDs as an authorized ordering key.
        self.multiplicity == Multiplicity::Single && !matches!(self.kind, Kind::Json | Kind::Object)
    }
}
fn sequence_equal(a: &[&Scalar], b: &[&Scalar]) -> Result<bool, Error> {
    if a.len() != b.len() {
        return Ok(false);
    }
    for (a, b) in a.iter().zip(b) {
        if a.compare(b)? != Ordering::Equal {
            return Ok(false);
        }
    }
    Ok(true)
}

fn json_compare(a: &serde_json::Value, b: &serde_json::Value) -> Result<Ordering, Error> {
    use serde_json::Value::*;
    fn rank(v: &serde_json::Value) -> u8 {
        match v {
            Null => 0,
            Bool(_) => 1,
            Number(_) => 2,
            String(_) => 3,
            Array(_) => 4,
            Object(_) => 5,
        }
    }
    Ok(match (a, b) {
        (Null, Null) => Ordering::Equal,
        (Bool(a), Bool(b)) => a.cmp(b),
        (Number(a), Number(b)) => {
            super::Number::parse(&a.to_string())?.cmp(&super::Number::parse(&b.to_string())?)
        }
        (String(a), String(b)) => a.cmp(b),
        (Array(a), Array(b)) => {
            for (a, b) in a.iter().zip(b) {
                let order = json_compare(a, b)?;
                if order != Ordering::Equal {
                    return Ok(order);
                }
            }
            a.len().cmp(&b.len())
        }
        (Object(a), Object(b)) => {
            let a = a.iter().collect::<BTreeMap<_, _>>();
            let b = b.iter().collect::<BTreeMap<_, _>>();
            for ((ak, av), (bk, bv)) in a.iter().zip(&b) {
                let order = ak.cmp(bk);
                if order != Ordering::Equal {
                    return Ok(order);
                }
                let order = json_compare(av, bv)?;
                if order != Ordering::Equal {
                    return Ok(order);
                }
            }
            a.len().cmp(&b.len())
        }
        _ => rank(a).cmp(&rank(b)),
    })
}
