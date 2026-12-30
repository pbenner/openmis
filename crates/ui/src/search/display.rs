//! Human-readable predicates retain exact values without exposing wire envelopes.
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};

pub fn filter_label(filter: &dto::FilterExpression) -> String {
    match filter {
        dto::FilterExpression::Variant1(f) => {
            let operator = match f.operator {
                dto::TypedFilterOperator::Eq => "equals",
                dto::TypedFilterOperator::Ne => "does not equal",
                dto::TypedFilterOperator::In => "is one of",
                dto::TypedFilterOperator::Lt => "is less than",
                dto::TypedFilterOperator::Lte => "is at most",
                dto::TypedFilterOperator::Gt => "is greater than",
                dto::TypedFilterOperator::Gte => "is at least",
                dto::TypedFilterOperator::Contains => "contains",
                dto::TypedFilterOperator::StartsWith => "starts with",
                dto::TypedFilterOperator::IsSet => "is set",
                dto::TypedFilterOperator::IsNull => "is unset",
            };
            let value = match (&f.value, &f.values) {
                (Presence::Present(v), _) => format!(" · {}", property_label(v)),
                (_, Presence::Present(v)) => format!(
                    " · {}",
                    v.iter().map(property_label).collect::<Vec<_>>().join(", ")
                ),
                _ => String::new(),
            };
            format!(
                "{} · {operator}{value}",
                f.field.strip_prefix("property:").unwrap_or(&f.field)
            )
        }
        dto::FilterExpression::Variant2(f) => {
            let join = match f.kind {
                dto::FilterExpressionVariant2Kind::All => " and ",
                dto::FilterExpressionVariant2Kind::Any => " or ",
            };
            format!(
                "({})",
                f.filters
                    .iter()
                    .map(filter_label)
                    .collect::<Vec<_>>()
                    .join(join)
            )
        }
        dto::FilterExpression::Variant3(f) => format!("Not ({})", filter_label(&f.filter)),
    }
}
pub fn property_label(value: &dto::PropertyValue) -> String {
    match value {
        dto::PropertyValue::Variant1(v) => scalar_label(v),
        dto::PropertyValue::Variant2(v) => format!(
            "[{}]",
            v.values
                .iter()
                .map(|v| match v {
                    Nullable::Null => "null".into(),
                    Nullable::Value(v) => scalar_label(v),
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}
fn scalar_label(value: &dto::ScalarValue) -> String {
    match value {
        dto::ScalarValue::Text { value }
        | dto::ScalarValue::MultilineText { value }
        | dto::ScalarValue::Date { value }
        | dto::ScalarValue::Hyperlink { value }
        | dto::ScalarValue::Xml { value } => {
            if value.is_empty() {
                "(empty text)".into()
            } else {
                value.clone()
            }
        }
        dto::ScalarValue::Integer { value } => value.0.clone(),
        dto::ScalarValue::Real { value } => value.0.clone(),
        dto::ScalarValue::Boolean { value } => value.to_string(),
        dto::ScalarValue::Timestamp { value } => value.0.clone(),
        dto::ScalarValue::Json { value } => value.0.clone(),
        dto::ScalarValue::Vocabulary { value } => {
            format!("{} · {}", value.term_code, value.vocabulary_code)
        }
        dto::ScalarValue::Object { value } => {
            format!("{} · {}", crate::records::label(&value.kind), value.id.0)
        }
    }
}
