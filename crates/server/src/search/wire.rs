//! Public wire values become comparison values without changing stored metadata.
use chrono::Datelike;
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_domain::search::{
    Error, Expression, Field, Number, Operand, Operator, Predicate, Real, Record, Scalar, Value,
};
use std::collections::BTreeMap;

pub fn kind_name(kind: &dto::EntityKind) -> &'static str {
    match kind {
        dto::EntityKind::Spaces => "spaces",
        dto::EntityKind::Projects => "projects",
        dto::EntityKind::Collections => "collections",
        dto::EntityKind::Objects => "objects",
        dto::EntityKind::Datasets => "datasets",
    }
}
pub fn scalar(value: &dto::ScalarValue) -> Result<Scalar, Error> {
    Ok(match value {
        dto::ScalarValue::Text { value } => Scalar::Text(value.clone()),
        dto::ScalarValue::MultilineText { value } => Scalar::MultilineText(value.clone()),
        dto::ScalarValue::Integer { value } => Scalar::Integer(Number::integer(&value.0)?),
        dto::ScalarValue::Real { value } => Scalar::Real(Real::parse(&value.0)?),
        dto::ScalarValue::Boolean { value } => Scalar::Boolean(*value),
        dto::ScalarValue::Date { value } => Scalar::Date(
            chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map_err(|_| Error::InvalidValue)?
                .num_days_from_ce(),
        ),
        dto::ScalarValue::Timestamp { value } => {
            let t =
                chrono::DateTime::parse_from_rfc3339(&value.0).map_err(|_| Error::InvalidValue)?;
            let nanos = t.timestamp_subsec_nanos();
            Scalar::Timestamp {
                seconds: t
                    .timestamp()
                    .checked_add(i64::from(nanos / 1_000_000_000))
                    .ok_or(Error::InvalidValue)?,
                nanos: nanos % 1_000_000_000,
            }
        }
        dto::ScalarValue::Hyperlink { value } => Scalar::Hyperlink(value.clone()),
        dto::ScalarValue::Xml { value } => Scalar::Xml(value.clone()),
        dto::ScalarValue::Json { value } => {
            Scalar::Json(serde_json::from_str(&value.0).map_err(|_| Error::InvalidValue)?)
        }
        dto::ScalarValue::Vocabulary { value } => Scalar::Vocabulary {
            vocabulary_code: value.vocabulary_code.clone(),
            term_code: value.term_code.clone(),
        },
        dto::ScalarValue::Object { value } if value.kind == dto::EntityKind::Objects => {
            Scalar::Object(value.id.0.clone())
        }
        _ => return Err(Error::WrongType),
    })
}
pub fn property(value: &dto::PropertyValue) -> Result<Value, Error> {
    Ok(match value {
        dto::PropertyValue::Variant1(v) => Value::Scalar(scalar(v)?),
        dto::PropertyValue::Variant2(v) => Value::Array {
            element_kind: serde_json::from_value(
                serde_json::to_value(&v.element_kind).map_err(|_| Error::WrongType)?,
            )
            .map_err(|_| Error::WrongType)?,
            values: v
                .values
                .iter()
                .map(|v| match v {
                    Nullable::Null => Ok(Scalar::Null),
                    Nullable::Value(v) => scalar(v),
                })
                .collect::<Result<_, _>>()?,
        },
    })
}
pub fn expression(value: &dto::FilterExpression) -> Result<Expression, Error> {
    Ok(match value {
        dto::FilterExpression::Variant1(v) => {
            use dto::TypedFilterOperator as Op;
            let operator = match v.operator {
                Op::Eq => Operator::Eq,
                Op::Ne => Operator::Ne,
                Op::In => Operator::In,
                Op::Lt => Operator::Lt,
                Op::Lte => Operator::Lte,
                Op::Gt => Operator::Gt,
                Op::Gte => Operator::Gte,
                Op::Contains => Operator::Contains,
                Op::StartsWith => Operator::StartsWith,
                Op::IsSet => Operator::IsSet,
                Op::IsNull => Operator::IsNull,
            };
            let operand = match (&v.value, &v.values) {
                (Presence::Missing, Presence::Missing) => Operand::None,
                (Presence::Present(value), Presence::Missing) => Operand::One(property(value)?),
                (Presence::Missing, Presence::Present(values)) => {
                    Operand::Many(values.iter().map(property).collect::<Result<_, _>>()?)
                }
                _ => return Err(Error::InvalidExpression),
            };
            Expression::Predicate(Predicate {
                field: Field::parse(&v.field)?,
                operator,
                operand,
            })
        }
        dto::FilterExpression::Variant2(v) => {
            let values = v.filters.iter().map(expression).collect::<Result<_, _>>()?;
            match v.kind {
                dto::FilterExpressionVariant2Kind::All => Expression::All(values),
                dto::FilterExpressionVariant2Kind::Any => Expression::Any(values),
            }
        }
        dto::FilterExpression::Variant3(v) => Expression::Not(Box::new(expression(&v.filter)?)),
    })
}
pub fn record(value: &dto::Entity) -> Result<Record, Error> {
    value.to_json().map_err(|_| Error::InvalidRecord)?;
    let mut fields =
        BTreeMap::from([(Field::Code, Value::Scalar(Scalar::Text(value.code.clone())))]);
    if let Presence::Present(name) = &value.display_name {
        fields.insert(Field::Name, Value::Scalar(Scalar::Text(name.clone())));
    }
    if let Presence::Present(code) = &value.type_code {
        fields.insert(
            Field::TypeCode,
            match code {
                Nullable::Null => Value::Null,
                Nullable::Value(c) => Value::Scalar(Scalar::Text(c.clone())),
            },
        );
    }
    match &value.placement {
        Presence::Present(Nullable::Null) => {
            fields.insert(Field::Location, Value::Null);
        }
        Presence::Present(Nullable::Value(p)) => {
            if let Presence::Present(id) = &p.parent_id {
                fields.insert(Field::Location, Value::Scalar(Scalar::Text(id.0.clone())));
            }
        }
        _ => {}
    }
    for (code, v) in &value.properties.0 {
        fields.insert(
            Field::Property(code.clone()),
            match v {
                Nullable::Null => Value::Null,
                Nullable::Value(v) => property(v)?,
            },
        );
    }
    Record::new(value.id.0.clone(), kind_name(&value.kind).into(), fields)
}
