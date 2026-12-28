//! Embedded schemas only: no deployment discovery, network, filesystem or domain policy.

use crate::problem::WireError;
use jsonschema::{Registry, Validator};
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, OnceLock},
};

const API: &str = "openapi.json";
const BUNDLE: &str = "model-bundle.schema.json";
// Resolution identity for embedded schemas, never a service endpoint or fetch target.
const BASE: &str = "https://openmis.invalid/contracts/";
const API_TEXT: &str = include_str!("../../../specs/001-openmis-foundation/contracts/openapi.json");
const BUNDLE_TEXT: &str =
    include_str!("../../../specs/001-openmis-foundation/contracts/model-bundle.schema.json");

struct Catalog {
    documents: BTreeMap<&'static str, Value>,
    registry: Registry<'static>,
    validators: Mutex<BTreeMap<String, Arc<Validator>>>,
}

impl Catalog {
    fn build() -> Result<Self, WireError> {
        let mut api: Value = serde_json::from_str(API_TEXT)
            .map_err(|_| WireError::new("invalid_embedded_contract", ""))?;
        api["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
        let bundle: Value = serde_json::from_str(BUNDLE_TEXT)
            .map_err(|_| WireError::new("invalid_embedded_contract", ""))?;
        let registry = Registry::new()
            .add(format!("{BASE}{API}"), api.clone())
            .and_then(|r| r.add(format!("{BASE}{BUNDLE}"), bundle.clone()))
            .and_then(|r| r.prepare())
            .map_err(|_| WireError::new("invalid_embedded_contract", ""))?;
        Ok(Self {
            documents: BTreeMap::from([(API, api), (BUNDLE, bundle)]),
            registry,
            validators: Mutex::new(BTreeMap::new()),
        })
    }

    fn schema(&self, document: &str, pointer: &str) -> Result<&Value, WireError> {
        self.documents
            .get(document)
            .and_then(|d| d.pointer(pointer))
            .ok_or_else(|| WireError::new("unsupported_schema", ""))
    }

    fn validator(&self, document: &str, pointer: &str) -> Result<Arc<Validator>, WireError> {
        let key = format!("{document}#{pointer}");
        let mut cache = self
            .validators
            .lock()
            .map_err(|_| WireError::new("contract_unavailable", ""))?;
        if let Some(validator) = cache.get(&key) {
            return Ok(Arc::clone(validator));
        }
        let validator = jsonschema::draft202012::options()
            .with_registry(&self.registry)
            .offline()
            .should_validate_formats(true)
            .build(&json!({"$ref": format!("{BASE}{key}")}))
            .map_err(|_| WireError::new("invalid_embedded_contract", &key))?;
        let validator = Arc::new(validator);
        cache.insert(key, Arc::clone(&validator));
        Ok(validator)
    }

    fn semantics(
        &self,
        document: &str,
        pointer: &str,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<(), WireError> {
        if depth > 256 {
            return Err(WireError::new("value_too_deep", path));
        }
        let schema = self.schema(document, pointer)?;
        if document == API {
            match pointer {
                "/components/schemas/JsonText" => {
                    serde_json::from_str::<Value>(
                        value
                            .as_str()
                            .ok_or_else(|| WireError::new("invalid_json_text", path))?,
                    )
                    .map_err(|_| WireError::new("invalid_json_text", path))?;
                }
                "/components/schemas/PropertyValue" if value["kind"] == "array" => {
                    if value["values"].as_array().is_some_and(|items| {
                        items
                            .iter()
                            .any(|v| !v.is_null() && v["kind"] != value["element_kind"])
                    }) {
                        return Err(WireError::new("array_element_kind_mismatch", path));
                    }
                }
                "/components/schemas/Placement" => {
                    if (value["kind"] == "shared") == value.get("parent_id").is_some() {
                        return Err(WireError::new("invalid_placement", path));
                    }
                }
                "/components/schemas/UpdateEntityRequest"
                    if value.as_object().is_some_and(|o| o.is_empty()) =>
                {
                    return Err(WireError::new("empty_update", path));
                }
                "/components/schemas/FilterExpression" => {
                    check_filter(value, 1, &mut 0, path)?;
                }
                _ => {}
            }
        }
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            let (target, fragment) = if let Some(fragment) = reference.strip_prefix('#') {
                (document, fragment)
            } else if reference == "./model-bundle.schema.json" {
                (BUNDLE, "")
            } else {
                return Err(WireError::new("unsupported_schema", ""));
            };
            self.semantics(target, fragment, value, path, depth + 1)?;
        }
        for keyword in ["oneOf", "anyOf"] {
            if let Some(branches) = schema.get(keyword).and_then(Value::as_array) {
                for (i, _) in branches.iter().enumerate() {
                    let branch = format!("{pointer}/{keyword}/{i}");
                    if self.validator(document, &branch)?.is_valid(value) {
                        self.semantics(document, &branch, value, path, depth + 1)?;
                        break;
                    }
                }
            }
        }
        if let Some(object) = value.as_object() {
            for (key, child) in object {
                let next_path = format!("{path}/{}", escape(key));
                if schema.get("properties").and_then(|p| p.get(key)).is_some() {
                    self.semantics(
                        document,
                        &format!("{pointer}/properties/{}", escape(key)),
                        child,
                        &next_path,
                        depth + 1,
                    )?;
                } else if schema
                    .get("additionalProperties")
                    .is_some_and(Value::is_object)
                {
                    self.semantics(
                        document,
                        &format!("{pointer}/additionalProperties"),
                        child,
                        &next_path,
                        depth + 1,
                    )?;
                }
            }
        }
        if let Some(array) = value.as_array()
            && schema.get("items").is_some_and(Value::is_object)
        {
            for (index, child) in array.iter().enumerate() {
                self.semantics(
                    document,
                    &format!("{pointer}/items"),
                    child,
                    &format!("{path}/{index}"),
                    depth + 1,
                )?;
            }
        }
        Ok(())
    }
}

fn escape(value: &str) -> String {
    value.replace('~', "~0").replace('/', "~1")
}

fn check_filter(
    value: &Value,
    depth: usize,
    count: &mut usize,
    path: &str,
) -> Result<(), WireError> {
    *count += 1;
    if depth > 8 || *count > 64 {
        return Err(WireError::new("filter_limit_exceeded", path));
    }
    if let Some(items) = value.get("filters").and_then(Value::as_array) {
        for item in items {
            check_filter(item, depth + 1, count, path)?;
        }
    }
    if let Some(item) = value.get("filter") {
        check_filter(item, depth + 1, count, path)?;
    }
    Ok(())
}

fn catalog() -> Result<&'static Catalog, WireError> {
    static CATALOG: OnceLock<Result<Catalog, WireError>> = OnceLock::new();
    CATALOG
        .get_or_init(Catalog::build)
        .as_ref()
        .map_err(Clone::clone)
}

pub fn validate(reference: &str, value: &Value) -> Result<(), WireError> {
    let (document, pointer) = reference.split_once('#').unwrap_or((reference, ""));
    let valid_name = (document == BUNDLE && pointer.is_empty())
        || (document == API
            && pointer
                .strip_prefix("/components/schemas/")
                .is_some_and(|n| !n.is_empty() && !n.contains('/')))
        || (document == BUNDLE
            && pointer
                .strip_prefix("/$defs/")
                .is_some_and(|n| !n.is_empty() && !n.contains('/')));
    if !valid_name {
        return Err(WireError::new("unsupported_schema", ""));
    }
    let catalog = catalog()?;
    catalog.schema(document, pointer)?;
    if let Err(error) = catalog.validator(document, pointer)?.validate(value) {
        return Err(WireError::new(
            "invalid_wire_value",
            error.instance_path().to_string(),
        ));
    }
    catalog.semantics(document, pointer, value, "", 0)
}

pub fn decode(reference: &str, text: &str) -> Result<Value, WireError> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    UniqueKeys::deserialize(&mut deserializer)
        .map_err(|_| WireError::new("invalid_or_ambiguous_json", ""))?;
    deserializer
        .end()
        .map_err(|_| WireError::new("invalid_or_ambiguous_json", ""))?;
    let value = serde_json::from_str(text).map_err(|_| WireError::new("invalid_json", ""))?;
    validate(reference, &value)?;
    Ok(value)
}

/// A separate token pass detects duplicate keys without converting number lexemes.
struct UniqueKeys;
impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Check;
        impl<'de> Visitor<'de> for Check {
            type Value = UniqueKeys;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("unambiguous JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueKeys, A::Error> {
                while seq.next_element::<UniqueKeys>()?.is_some() {}
                Ok(UniqueKeys)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueKeys, A::Error> {
                let mut keys = BTreeSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !keys.insert(key) {
                        return Err(serde::de::Error::custom("Duplicate JSON key"));
                    }
                    map.next_value::<UniqueKeys>()?;
                }
                Ok(UniqueKeys)
            }
        }
        deserializer.deserialize_any(Check)
    }
}
