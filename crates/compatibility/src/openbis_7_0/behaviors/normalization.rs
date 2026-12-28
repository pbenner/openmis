use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use openmis_domain::{
    entities::values::{Multiplicity, PropertyValue, ScalarValue},
    metadata::validation::{Reason, ValidationError},
};

fn error() -> ValidationError {
    ValidationError::new(Reason::InvalidValue)
}

/// Native REAL is IEEE binary64. Match the Java 21 shortest decimal selection
/// (at least two significant digits), then its plain/scientific display rules.
/// This is normalization, never an intermediate representation for INTEGER/JSON.
pub(super) fn real(input: &str) -> Result<String, ValidationError> {
    let number: f64 = match input {
        "NaN" => return Ok("NaN".into()),
        "Infinity" => return Ok("Infinity".into()),
        "-Infinity" => return Ok("-Infinity".into()),
        _ => input.parse().map_err(|_| error())?,
    };
    if input
        .bytes()
        .any(|b| !matches!(b, b'0'..=b'9' | b'-' | b'+' | b'e' | b'E' | b'.'))
    {
        return Err(error());
    }
    if number.is_infinite() {
        return Ok(if number.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into());
    }
    if number == 0.0 {
        return Ok(if number.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .into());
    }
    let value = number.abs();
    let mut shortest = None;
    for precision in 2..=17 {
        let candidate = format!("{:.*e}", precision - 1, value);
        if candidate.parse::<f64>().map_err(|_| error())?.to_bits() == value.to_bits() {
            shortest = Some(candidate);
            break;
        }
    }
    let shortest = shortest.ok_or_else(error)?;
    let (mantissa, exponent) = shortest.split_once('e').ok_or_else(error)?;
    let exponent: i32 = exponent.parse().map_err(|_| error())?;
    let digits = mantissa.replace('.', "").trim_end_matches('0').to_owned();
    let mut output = if number.is_sign_negative() {
        "-".to_owned()
    } else {
        String::new()
    };
    if (-3..7).contains(&exponent) {
        let point = exponent + 1;
        if point <= 0 {
            output.push_str("0.");
            output.push_str(&"0".repeat((-point) as usize));
            output.push_str(&digits);
        } else if point as usize >= digits.len() {
            output.push_str(&digits);
            output.push_str(&"0".repeat(point as usize - digits.len()));
            output.push_str(".0");
        } else {
            output.push_str(&digits[..point as usize]);
            output.push('.');
            output.push_str(&digits[point as usize..]);
        }
    } else {
        output.push_str(&digits[..1]);
        output.push('.');
        output.push_str(if digits.len() == 1 { "0" } else { &digits[1..] });
        output.push('E');
        output.push_str(&exponent.to_string());
    }
    Ok(output)
}
fn timestamp(value: &str) -> Result<String, ValidationError> {
    let parsed = DateTime::parse_from_rfc3339(value)
        .or_else(|_| DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S %z"))
        .map_err(|_| error())?
        .with_timezone(&Utc);
    if parsed.nanosecond() != 0 || !(1..=9999).contains(&parsed.year()) {
        return Err(error());
    }
    Ok(parsed.format("%Y-%m-%d %H:%M:%S +0000").to_string())
}
fn scalar(kind: &str, value: &str) -> Result<ScalarValue, ValidationError> {
    use ScalarValue::*;
    if value.contains('\0') {
        return Err(error());
    }
    Ok(match kind {
        "VARCHAR" => Text(value.into()),
        "MULTILINE_VARCHAR" => MultilineText(value.into()),
        "INTEGER" => Integer(value.parse::<i64>().map_err(|_| error())?.to_string()),
        "REAL" => Real(real(value)?),
        "BOOLEAN" => Boolean(match value.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => true,
            "false" | "no" | "0" => false,
            _ => return Err(error()),
        }),
        "DATE" => {
            let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| error())?;
            if !(1..=9999).contains(&date.year()) || date.format("%Y-%m-%d").to_string() != value {
                return Err(error());
            }
            Date(value.into())
        }
        "TIMESTAMP" => Timestamp(timestamp(value)?),
        "HYPERLINK" => {
            if !["http://", "https://", "ftp://"]
                .iter()
                .any(|s| value.starts_with(s))
                || value.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(error());
            }
            let bytes = value.as_bytes();
            for (i, b) in bytes.iter().enumerate() {
                if *b == b'%'
                    && (i + 2 >= bytes.len()
                        || !bytes[i + 1].is_ascii_hexdigit()
                        || !bytes[i + 2].is_ascii_hexdigit())
                {
                    return Err(error());
                }
            }
            let url = url::Url::parse(value).map_err(|_| error())?;
            if url.host_str().is_none() {
                return Err(error());
            }
            Hyperlink(value.into())
        }
        "XML" => {
            roxmltree::Document::parse_with_options(
                value,
                roxmltree::ParsingOptions {
                    allow_dtd: false,
                    nodes_limit: 262144,
                    entity_resolver: None,
                },
            )
            .map_err(|e| {
                ValidationError::new(match e {
                    roxmltree::Error::DtdDetected => Reason::UnverifiedBehavior,
                    roxmltree::Error::NodesLimitReached => Reason::Budget,
                    _ => Reason::InvalidValue,
                })
            })?;
            Xml(value.into())
        }
        "JSON" => {
            // Validate without reserializing: duplicates, key order and integers
            // beyond binary64 precision remain in the native JSON text.
            serde_json::from_str::<&serde_json::value::RawValue>(value).map_err(|_| error())?;
            Json(value.into())
        }
        _ => return Err(ValidationError::new(Reason::UnverifiedBehavior)),
    })
}

/// Interpret the native property-string form. This helper performs no I/O and
/// does not authorize or certify a mutation. Reference values require validate_in.
pub fn normalize_value(kind: &str, value: &str) -> Result<PropertyValue, ValidationError> {
    if value.len() > 1_048_576 {
        return Err(ValidationError::new(Reason::Budget));
    }
    if value.is_empty() {
        return Err(ValidationError::new(Reason::UnrepresentableEmpty));
    }
    let (multiplicity, values) = match kind {
        "ARRAY_INTEGER" | "ARRAY_REAL" | "ARRAY_STRING" | "ARRAY_TIMESTAMP" => {
            let array: Vec<serde_json::Value> = serde_json::from_str(value).map_err(|_| error())?;
            if array.is_empty() {
                return Err(ValidationError::new(Reason::UnrepresentableEmpty));
            }
            if array.len() > 4096 {
                return Err(ValidationError::new(Reason::Budget));
            }
            let element = match kind {
                "ARRAY_INTEGER" => "INTEGER",
                "ARRAY_REAL" => "REAL",
                "ARRAY_STRING" => "VARCHAR",
                _ => "TIMESTAMP",
            };
            let mut values = Vec::with_capacity(array.len());
            for item in array {
                values.push(match item {
                    serde_json::Value::Null => ScalarValue::Null,
                    serde_json::Value::Number(n) if matches!(element, "INTEGER" | "REAL") => {
                        scalar(element, &n.to_string())?
                    }
                    serde_json::Value::String(s)
                        if matches!(element, "VARCHAR" | "TIMESTAMP" | "REAL") =>
                    {
                        scalar(element, &s)?
                    }
                    _ => return Err(error()),
                });
            }
            (Multiplicity::OrderedArray, values)
        }
        _ => (Multiplicity::Single, vec![scalar(kind, value)?]),
    };
    Ok(PropertyValue {
        native_datatype: kind.into(),
        multiplicity,
        values,
    })
}

pub(super) fn normalize_scalar(
    kind: &str,
    value: &ScalarValue,
) -> Result<ScalarValue, ValidationError> {
    use ScalarValue::*;
    let raw = match value {
        Null => return Ok(Null),
        Vocabulary { .. } | Object(_) => return Ok(value.clone()),
        Boolean(v) => v.to_string(),
        Text(v) | MultilineText(v) | Integer(v) | Real(v) | Date(v) | Timestamp(v)
        | Hyperlink(v) | Xml(v) | Json(v) => v.clone(),
    };
    // Empty string members of a nonempty native string array are representable.
    if raw.is_empty() && kind != "ARRAY_STRING" {
        return Err(ValidationError::new(Reason::UnrepresentableEmpty));
    }
    let kind = match kind {
        "ARRAY_INTEGER" => "INTEGER",
        "ARRAY_REAL" => "REAL",
        "ARRAY_STRING" => "VARCHAR",
        "ARRAY_TIMESTAMP" => "TIMESTAMP",
        _ => kind,
    };
    scalar(kind, &raw)
}
