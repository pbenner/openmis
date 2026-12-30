//! Rebuildable version-1 index encodings; these are never native stored values.
//! Keys use unsigned byte order, independently of database locale or float width.
use super::{Error, Multiplicity, Number, Real, Scalar, Value, ValueType};
use serde_json::{Value as Json, json};

impl ValueType {
    pub fn order_key(&self, value: Option<&Value>) -> Result<Vec<u8>, Error> {
        if !self.sortable() {
            return Err(Error::InvalidSort);
        }
        let Some(value) = value else {
            return Ok(vec![0]);
        };
        self.validate(value)?;
        if *value == Value::Null {
            return Ok(vec![1]);
        }
        let Value::Scalar(scalar) = value else {
            return Err(Error::InvalidSort);
        };
        let mut key = vec![2];
        match scalar {
            Scalar::Text(s) | Scalar::MultilineText(s) | Scalar::Hyperlink(s) | Scalar::Xml(s) => {
                key.extend_from_slice(s.as_bytes())
            }
            Scalar::Integer(n) => key.extend(n.index_key()),
            Scalar::Real(n) => match n {
                Real::NegativeInfinity => key.push(0),
                Real::Finite(n) => {
                    key.push(1);
                    key.extend(n.index_key());
                }
                Real::PositiveInfinity => key.push(2),
                Real::NaN => key.push(3),
            },
            Scalar::Boolean(v) => key.push(u8::from(*v)),
            Scalar::Date(v) => key.extend_from_slice(&((*v as u32) ^ (1 << 31)).to_be_bytes()),
            Scalar::Timestamp { seconds, nanos } => {
                key.extend_from_slice(&((*seconds as u64) ^ (1 << 63)).to_be_bytes());
                key.extend_from_slice(&nanos.to_be_bytes());
            }
            Scalar::Vocabulary {
                vocabulary_code,
                term_code,
            } => {
                key.extend_from_slice(vocabulary_code.as_bytes());
                key.push(0); // codes reject NUL
                key.extend_from_slice(term_code.as_bytes());
            }
            _ => return Err(Error::InvalidSort),
        }
        Ok(key)
    }

    pub fn equality_key(&self, value: &Value) -> Result<Vec<u8>, Error> {
        self.validate(value)?;
        let encoded = match value {
            Value::Null => json!(["null"]),
            Value::Scalar(s) => json!(["scalar", scalar(s)?]),
            Value::Array { values, .. } => {
                let mut keys = values
                    .iter()
                    .map(|s| serde_json::to_string(&scalar(s)?).map_err(|_| Error::InvalidValue))
                    .collect::<Result<Vec<_>, _>>()?;
                if self.multiplicity == Multiplicity::UnorderedSet {
                    keys.sort();
                    keys.dedup();
                }
                json!(["array", keys])
            }
        };
        serde_json::to_vec(&encoded).map_err(|_| Error::InvalidValue)
    }
}
fn scalar(value: &Scalar) -> Result<Json, Error> {
    if let Scalar::Json(value) = value {
        Ok(json!(["json", normalized_json(value)?]))
    } else {
        serde_json::to_value(value).map_err(|_| Error::InvalidValue)
    }
}
fn normalized_json(value: &Json) -> Result<Json, Error> {
    Ok(match value {
        Json::Null => json!(["null"]),
        Json::Bool(v) => json!(["bool", v]),
        Json::String(v) => json!(["string", v]),
        Json::Number(v) => json!(["number", Number::parse(&v.to_string())?.to_string()]),
        Json::Array(v) => json!([
            "array",
            v.iter()
                .map(normalized_json)
                .collect::<Result<Vec<_>, _>>()?
        ]),
        Json::Object(v) => {
            let ordered = v
                .iter()
                .map(|(k, v)| Ok((k, normalized_json(v)?)))
                .collect::<Result<std::collections::BTreeMap<_, _>, Error>>()?;
            json!(["object", ordered])
        }
    })
}
