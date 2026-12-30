//! Stable identities make inserting a definition distinct from changing every
//! following array element. Array ordering is still reported explicitly.
use super::ReviewError;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn key(kind: &str, value: &Value) -> Result<String, ReviewError> {
    let identity = match kind {
        "entityTypes" | "propertyDefinitions" | "vocabularies" | "behaviorReferences" => {
            value.get("ref")
        }
        "propertyAssignments" => {
            return Ok(json!([value["ownerType"], value["property"]]).to_string());
        }
        "vocabularyTerms" => return Ok(json!([value["vocabulary"], value["code"]]).to_string()),
        "dependencies" => return Ok(json!([value["packageId"], value["generation"]]).to_string()),
        _ => return Err(ReviewError::Invalid),
    }
    .ok_or(ReviewError::Invalid)?;
    Ok(identity.to_string())
}
fn keyed(kind: &str, depth: usize) -> bool {
    depth == 1 && kind == "dependencies"
        || depth == 2
            && matches!(
                kind,
                "entityTypes"
                    | "propertyDefinitions"
                    | "propertyAssignments"
                    | "vocabularies"
                    | "vocabularyTerms"
                    | "behaviorReferences"
            )
}
fn index<'a>(kind: &str, values: &'a [Value]) -> Result<BTreeMap<String, &'a Value>, ReviewError> {
    if values.len() > 65_536 {
        return Err(ReviewError::Capacity);
    }
    let mut result = BTreeMap::new();
    for value in values {
        if result.insert(key(kind, value)?, value).is_some() {
            return Err(ReviewError::Rejected);
        }
    }
    Ok(result)
}
pub(super) fn validate_keys(value: &Value) -> Result<(), ReviewError> {
    for name in [
        "entityTypes",
        "propertyDefinitions",
        "propertyAssignments",
        "vocabularies",
        "vocabularyTerms",
        "behaviorReferences",
    ] {
        index(
            name,
            value["definitions"][name]
                .as_array()
                .ok_or(ReviewError::Invalid)?,
        )?;
    }
    index(
        "dependencies",
        value["dependencies"]
            .as_array()
            .ok_or(ReviewError::Invalid)?,
    )?;
    Ok(())
}
fn escaped(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
#[derive(Default)]
pub(super) struct Changes {
    values: Vec<Value>,
    bytes: usize,
    visited: usize,
}
impl Changes {
    pub fn values(&self) -> &[Value] {
        &self.values
    }
    fn add(
        &mut self,
        kind: &str,
        path: &str,
        description: String,
        blocking: bool,
    ) -> Result<(), ReviewError> {
        let value = json!({"kind":kind,"definition_path":path,"description":description,"blocking":blocking});
        self.bytes += value.to_string().len();
        if self.values.len() >= 200_000 || self.bytes > 64 * 1024 * 1024 {
            return Err(ReviewError::Capacity);
        }
        self.values.push(value);
        Ok(())
    }
    pub fn compare(
        &mut self,
        base: &str,
        before: &Value,
        after: &Value,
    ) -> Result<(), ReviewError> {
        let path = format!("{base}#");
        if before == after {
            return self.add(
                "equivalent",
                &path,
                "All exported definitions and metadata are unchanged from this exact base.".into(),
                false,
            );
        }
        self.walk(&path, "", Some(before), Some(after), 0)
    }
    fn walk(
        &mut self,
        path: &str,
        field: &str,
        before: Option<&Value>,
        after: Option<&Value>,
        depth: usize,
    ) -> Result<(), ReviewError> {
        self.visited += 1;
        if depth > 128 || self.visited > 2_000_000 {
            return Err(ReviewError::Capacity);
        }
        if before == after {
            return Ok(());
        }
        match (before,after) {
            (None,Some(v)) => self.add(if field=="dependencies" {"dependency"} else {"addition"}, path, format!("Added {path}: {v}. Native compatibility is not assessed."), false),
            (Some(v),None) => self.add("conflict", path, format!("Removed {path}: {v}. Existing records or references may depend on this content; compatibility assessment is required."), true),
            (Some(Value::Object(a)),Some(Value::Object(b))) => {
                for k in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                    self.walk(&format!("{path}/{}",escaped(k)), k, a.get(k), b.get(k), depth+1)?;
                }
                Ok(())
            },
            (Some(Value::Array(a)),Some(Value::Array(b))) if keyed(field, depth) => {
                let old=index(field,a)?; let new=index(field,b)?;
                let old_order = a.iter().map(|v|key(field,v)).collect::<Result<Vec<_>,_>>()?;
                let new_order = b.iter().map(|v|key(field,v)).collect::<Result<Vec<_>,_>>()?;
                let old_common: Vec<_> = old_order.iter().filter(|k|new.contains_key(*k)).collect();
                let new_common: Vec<_> = new_order.iter().filter(|k|old.contains_key(*k)).collect();
                if old_common != new_common {
                    self.add("update", path, format!("Order changed at {path}: {} -> {}.",json!(old_order),json!(new_order)), false)?;
                }
                for k in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
                    self.walk(&format!("{path}/@{}", escaped(k)), field, old.get(k).copied(), new.get(k).copied(), depth+1)?;
                }
                Ok(())
            },
            (Some(a),Some(b)) => self.add("update", path, format!("Changed {path}: {a} -> {b}. Native compatibility is not assessed."), false),
            _ => Err(ReviewError::Invalid),
        }
    }
}
