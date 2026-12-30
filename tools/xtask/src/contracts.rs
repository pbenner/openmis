//! Contract inventory and explicit coverage gates. No inferred implementation success.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const CONTRACTS: &str = "specs/001-openmis-foundation/contracts";
const CLIENTS: [&str; 4] = ["rust_async", "rust_blocking", "python_sync", "python_async"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    operation_id: String,
    method: String,
    path: String,
    result_kind: Option<String>,
}

pub fn catalog(api: &Value) -> Result<Vec<Operation>, String> {
    let kinds: BTreeSet<_> = api["components"]["schemas"]["OperationResult"]["oneOf"]
        .as_array()
        .ok_or("Missing operation result union")?
        .iter()
        .filter_map(|v| v["properties"]["kind"]["const"].as_str())
        .collect();
    let mut ids = BTreeSet::new();
    let mut result = Vec::new();
    for (path, methods) in api["paths"].as_object().ok_or("Missing paths")? {
        for (method, definition) in methods.as_object().ok_or("Invalid path definition")? {
            if !["get", "post", "put", "patch", "delete", "head", "options"]
                .contains(&method.as_str())
            {
                continue;
            }
            let id = definition["operationId"]
                .as_str()
                .ok_or("Missing operationId")?;
            if !ids.insert(id) {
                return Err(format!("Duplicate operationId: {id}"));
            }
            let kind = definition
                .get("x-operation-result-kind")
                .and_then(Value::as_str);
            if definition["x-durable-mutation"] == true {
                if !kind.is_some_and(|k| kinds.contains(k)) {
                    return Err(format!("Unknown durable result for {id}"));
                }
                if definition["responses"].get("202").is_none() {
                    return Err(format!("Durable operation {id} lacks 202 response"));
                }
                let parameters = definition["parameters"]
                    .as_array()
                    .ok_or("Missing mutation parameters")?;
                if !parameters.iter().any(|p| {
                    p["$ref"]
                        .as_str()
                        .is_some_and(|r| r.ends_with("/IdempotencyKey"))
                }) {
                    return Err(format!("Durable operation {id} lacks idempotency key"));
                }
            } else if kind.is_some() {
                return Err(format!("Nondurable operation {id} declares durable result"));
            }
            result.push(Operation {
                operation_id: id.into(),
                method: method.clone(),
                path: path.clone(),
                result_kind: kind.map(str::to_owned),
            });
        }
    }
    result.sort_by(|a, b| a.operation_id.cmp(&b.operation_id));
    Ok(result)
}

fn references(value: &Value, document: &Value, bundle: &Value) -> Result<(), String> {
    match value {
        Value::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                if reference != "./model-bundle.schema.json"
                    && !reference
                        .strip_prefix('#')
                        .is_some_and(|p| document.pointer(p).is_some())
                {
                    return Err(format!("Unresolved or external reference: {reference}"));
                }
                if reference == "./model-bundle.schema.json" && !bundle.is_object() {
                    return Err("Missing bundle schema".into());
                }
            }
            for child in object.values() {
                references(child, document, bundle)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                references(child, document, bundle)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    path: String,
    symbol: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Coverage {
    operation: Operation,
    owner: String,
    stories: Vec<String>,
    handler: Option<Source>,
    clients: BTreeMap<String, Option<Source>>,
    positive_cases: Vec<Source>,
    negative_cases: Vec<Source>,
    #[serde(default)]
    measurements: BTreeMap<String, Measurement>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measurement {
    report: String,
    sha256: String,
    success_calls: Vec<usize>,
    negative_calls: Vec<usize>,
}
impl Measurement {
    fn validate(&self) -> Result<(), String> {
        let path = Path::new(&self.report);
        let success: BTreeSet<_> = self.success_calls.iter().collect();
        let negative: BTreeSet<_> = self.negative_calls.iter().collect();
        if path.is_absolute()
            || !self.report.starts_with("artifacts/")
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            || success.is_empty()
            || negative.is_empty()
            || success.len() != self.success_calls.len()
            || negative.len() != self.negative_calls.len()
            || !success.is_disjoint(&negative)
        {
            return Err("Invalid measured coverage reference".into());
        }
        // Artifacts are intentionally not required by the clean-checkout static gate.
        // collect_us7_evidence verifies their bytes and the actual indexed calls.
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CoverageFile {
    version: u32,
    operations: Vec<Coverage>,
}

fn source_exists(root: &Path, source: &Source) -> Result<(), String> {
    let relative = Path::new(&source.path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || source.symbol.is_empty()
    {
        return Err("Invalid coverage source reference".into());
    }
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|_| format!("Missing coverage source {}", source.path))?;
    if !path.starts_with(root) {
        return Err("Coverage source escapes workspace".into());
    }
    let source_text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if !source_text.contains(&source.symbol) {
        return Err(format!(
            "Missing coverage symbol {} in {}",
            source.symbol, source.path
        ));
    }
    Ok(())
}

fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}

pub fn check(root: &Path, scope: &str) -> Result<(), String> {
    if ![
        "schemas",
        "foundation",
        "US1",
        "US2",
        "US3",
        "US4",
        "US5",
        "US6",
        "US7",
        "full",
    ]
    .contains(&scope)
    {
        return Err("Unknown contract scope".into());
    }
    let generated = std::process::Command::new("python3")
        .arg(root.join("tools/generate_wire_types.py"))
        .arg("--contracts")
        .arg(root.join(CONTRACTS))
        .arg("--output")
        .arg(root.join("crates/contracts/src"))
        .arg("--check")
        .output()
        .map_err(|e| format!("Generator check requires Python 3 and rustfmt on PATH: {e}"))?;
    if !generated.status.success() {
        return Err(format!(
            "Generated wire types check failed: {}",
            String::from_utf8_lossy(&generated.stderr)
        ));
    }
    let api = read_json(&root.join(CONTRACTS).join("openapi.json"))?;
    let bundle = read_json(&root.join(CONTRACTS).join("model-bundle.schema.json"))?;
    references(&api, &api, &bundle)?;
    references(&bundle, &bundle, &bundle)?;
    let operations = catalog(&api)?;
    let corpus = read_json(&root.join("tests/contracts/wire-cases.json"))?;
    let mut covered = BTreeSet::new();
    for case in corpus.as_array().ok_or("Invalid wire corpus")? {
        let reference = case["schema"].as_str().ok_or("Missing corpus schema")?;
        let result = openmis_contracts::decode(reference, &case["value"].to_string());
        if result.is_ok() != (case["valid"] == true) {
            return Err(format!("Wire corpus failure: {}", case["name"]));
        }
        if case["valid"] == true {
            covered.insert(reference.to_owned());
        }
    }
    for (prefix, schemas) in [
        (
            "openapi.json#/components/schemas/",
            &api["components"]["schemas"],
        ),
        ("model-bundle.schema.json#/$defs/", &bundle["$defs"]),
    ] {
        for name in schemas.as_object().ok_or("Missing named schemas")?.keys() {
            if !covered.contains(&format!("{prefix}{name}")) {
                return Err(format!("Missing positive wire case: {name}"));
            }
        }
    }
    let coverage: CoverageFile = serde_json::from_value(read_json(
        &root.join("tests/contracts/operation-coverage.json"),
    )?)
    .map_err(|e| e.to_string())?;
    if coverage.version != 1 {
        return Err("Unsupported coverage version".into());
    }
    let mut declared: Vec<_> = coverage
        .operations
        .iter()
        .map(|c| c.operation.clone())
        .collect();
    declared.sort_by(|a, b| a.operation_id.cmp(&b.operation_id));
    if declared != operations {
        return Err("Operation coverage inventory differs from OpenAPI".into());
    }
    let mut missing = Vec::new();
    let mut selected = 0;
    for entry in &coverage.operations {
        if entry.owner.is_empty()
            || entry.stories.is_empty()
            || entry
                .clients
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                != CLIENTS.into_iter().collect()
        {
            return Err(format!(
                "Incomplete ownership declaration: {}",
                entry.operation.operation_id
            ));
        }
        for source in entry
            .handler
            .iter()
            .chain(entry.clients.values().flatten())
            .chain(&entry.positive_cases)
            .chain(&entry.negative_cases)
        {
            source_exists(root, source)?;
        }
        if !entry.measurements.is_empty() {
            if entry
                .measurements
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                != CLIENTS.into_iter().collect()
            {
                return Err("Measured coverage requires all four client surfaces".into());
            }
            for measured in entry.measurements.values() {
                measured.validate()?;
            }
        }
        if scope == "schemas" || !(scope == "full" || entry.stories.iter().any(|s| s == scope)) {
            continue;
        }
        selected += 1;
        let missing_clients = (scope == "full" || scope == "US7")
            && (entry.clients.values().any(Option::is_none) || entry.measurements.is_empty());
        if entry.handler.is_none()
            || missing_clients
            || entry.positive_cases.is_empty()
            || entry.negative_cases.is_empty()
        {
            missing.push(entry.operation.operation_id.as_str());
        }
    }
    if scope != "schemas" && selected == 0 {
        return Err(format!("No operations selected for {scope}"));
    }
    if !missing.is_empty() {
        return Err(format!(
            "Coverage incomplete for {scope}: {} of {selected} operations lack handlers, required client methods, measured references or positive/negative cases: {}",
            missing.len(),
            missing.join(", ")
        ));
    }
    println!(
        "Contract scope {scope} passed: {} operations inventoried; {selected} implementation records selected. This is a static contract/coverage check, not execution or compatibility acceptance.",
        operations.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_references_reject_escaped_paths_and_ambiguous_call_indices() {
        let valid = serde_json::json!({
            "report": "artifacts/native/case.json", "sha256": "a".repeat(64),
            "success_calls": [0, 1], "negative_calls": [2]
        });
        assert!(
            serde_json::from_value::<Measurement>(valid.clone())
                .unwrap()
                .validate()
                .is_ok()
        );
        for (key, value) in [
            ("report", serde_json::json!("artifacts/../outside.json")),
            ("report", serde_json::json!("/absolute/case.json")),
            ("sha256", serde_json::json!("not-a-digest")),
            ("success_calls", serde_json::json!([])),
            ("success_calls", serde_json::json!([0, 0])),
            ("negative_calls", serde_json::json!([1])),
        ] {
            let mut altered = valid.clone();
            altered[key] = value;
            assert!(
                serde_json::from_value::<Measurement>(altered)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }

    fn api() -> Value {
        serde_json::from_str(include_str!(
            "../../../specs/001-openmis-foundation/contracts/openapi.json"
        ))
        .unwrap()
    }
    #[test]
    fn exact_operation_inventory_and_result_mappings() {
        assert_eq!(catalog(&api()).unwrap().len(), 96);
    }
    #[test]
    fn duplicate_operation_and_unknown_result_fail() {
        let mut value = api();
        value["paths"]["/capabilities"]["get"]["operationId"] = "get_health".into();
        assert!(catalog(&value).unwrap_err().contains("Duplicate"));
        let mut value = api();
        value["paths"]["/entities/{kind}"]["post"]["x-operation-result-kind"] = "invented".into();
        assert!(
            catalog(&value)
                .unwrap_err()
                .contains("Unknown durable result")
        );
    }
}
