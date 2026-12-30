use openmis_contracts::{dto, values::Presence};
use serde_json::{Map, Value};

pub(super) fn object(value: &Presence<dto::JsonText>) -> Result<Map<String, Value>, &'static str> {
    match value {
        Presence::Missing => Ok(Map::new()),
        Presence::Present(value) => match serde_json::from_str(&value.0) {
            Ok(Value::Object(value)) => Ok(value),
            _ => Err("The native field metadata is invalid. Reload the definitions."),
        },
    }
}
pub(super) fn boolean(value: Option<&Value>, default: bool) -> Result<bool, &'static str> {
    match value {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("A native field flag is invalid. Reload the definitions."),
    }
}
pub(super) fn text(value: Option<&Value>) -> Result<Option<String>, &'static str> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        _ => Err("A native field label is invalid. Reload the definitions."),
    }
}
