use super::{Error, Field, Record, Scalar, Schema, Value, ValueType, identity};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Asc,
    Desc,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortTerm {
    pub field: Field,
    pub direction: Direction,
}
#[derive(Debug, Clone)]
pub struct SortPlan {
    terms: Vec<(SortTerm, ValueType)>,
}
/// Internal checkpoint only. Option::None (absent) and Value::Null remain distinct.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortKey {
    id: String,
    kind: String,
    values: Vec<Option<Value>>,
}
impl SortPlan {
    pub fn normalized_terms(mut terms: Vec<SortTerm>) -> Result<Vec<SortTerm>, Error> {
        if terms.len() > 5 {
            return Err(Error::InvalidSort);
        }
        let mut fields = BTreeSet::new();
        for term in &terms {
            if !fields.insert(term.field.clone()) {
                return Err(Error::InvalidSort);
            }
        }
        if !fields.contains(&Field::Id) {
            terms.push(SortTerm {
                field: Field::Id,
                direction: Direction::Asc,
            });
        }
        Ok(terms)
    }
    pub fn compile(terms: Vec<SortTerm>, schema: &Schema) -> Result<Self, Error> {
        let terms = Self::normalized_terms(terms)?
            .into_iter()
            .map(|term| {
                let definition = schema.definition(&term.field)?;
                if !definition.sortable() {
                    return Err(Error::InvalidSort);
                }
                Ok((term, definition))
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self { terms })
    }
    pub fn terms(&self) -> impl Iterator<Item = &SortTerm> {
        self.terms.iter().map(|(term, _)| term)
    }
    pub fn key(&self, record: &Record) -> Result<SortKey, Error> {
        let key = SortKey {
            id: record.id.clone(),
            kind: record.kind.clone(),
            values: self
                .terms
                .iter()
                .map(|(term, _)| record.value(&term.field).map(|v| v.into_owned()))
                .collect(),
        };
        self.validate_key(&key)?;
        Ok(key)
    }
    pub fn validate_key(&self, key: &SortKey) -> Result<(), Error> {
        if !identity(&key.id, 1024)
            || !identity(&key.kind, 64)
            || key.values.len() != self.terms.len()
        {
            return Err(Error::InvalidRecord);
        }
        for ((term, definition), cell) in self.terms.iter().zip(&key.values) {
            if let Some(value) = cell {
                definition.validate(value)?;
            }
            if term.field == Field::Id
                && !matches!(cell,Some(Value::Scalar(Scalar::Text(id))) if id==&key.id)
            {
                return Err(Error::InvalidRecord);
            }
        }
        Ok(())
    }
    pub fn compare(&self, a: &Record, b: &Record) -> Result<Ordering, Error> {
        self.compare_key(&self.key(a)?, &self.key(b)?)
    }
    pub fn compare_key(&self, a: &SortKey, b: &SortKey) -> Result<Ordering, Error> {
        self.validate_key(a)?;
        self.validate_key(b)?;
        for (((term, _), a), b) in self.terms.iter().zip(&a.values).zip(&b.values) {
            let order = cell(a, b)?;
            if order != Ordering::Equal {
                return Ok(if term.direction == Direction::Desc {
                    order.reverse()
                } else {
                    order
                });
            }
        }
        // IDs are scoped by entity kind. This final disambiguator also handles
        // imported installations whose different kinds share an opaque ID.
        Ok(a.kind.cmp(&b.kind))
    }
}
fn cell(a: &Option<Value>, b: &Option<Value>) -> Result<Ordering, Error> {
    Ok(match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(Value::Null), Some(Value::Null)) => Ordering::Equal,
        (Some(Value::Null), _) => Ordering::Less,
        (_, Some(Value::Null)) => Ordering::Greater,
        (Some(Value::Scalar(a)), Some(Value::Scalar(b))) => a.compare(b)?,
        _ => return Err(Error::WrongType),
    })
}
