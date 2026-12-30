//! Declarative-to-native semantic projection for the pinned schema 213 profile.
//! This creates no approval and executes no script. Native observations, source
//! inventory validation and verified behavior capabilities are separate gates.
use openmis_domain::metadata::{
    bundle::ModelBundle,
    preview::{Constraints, DefinitionKey, DefinitionKind, TargetDefinition},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionError {
    pub path: String,
    pub message: String,
}
/// Selected by trusted catalog/provider configuration, never inferred from a
/// candidate's editable logical namespace or package name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceSemantics {
    NativeDeclarations,
    BamV0,
}
fn error(path: &str, message: &str) -> ProjectionError {
    ProjectionError {
        path: path.into(),
        message: message.into(),
    }
}
fn string<'a>(v: &'a Value, path: &str) -> Result<&'a str, ProjectionError> {
    v.as_str()
        .ok_or_else(|| error(path, "Expected a source string"))
}
fn namespace(v: &Value) -> Result<&str, ProjectionError> {
    let value = string(v, "namespace")?;
    if matches!(value, "openbis" | "bam-masterdata") {
        Ok(value)
    } else {
        Err(error("namespace", "No verified native namespace mapping"))
    }
}
fn code(v: &Value, max: usize) -> Result<String, ProjectionError> {
    let s = string(v, "code")?;
    if s.is_empty() || s.chars().count() > max || s.contains('\0') {
        return Err(error(s, "Native identity length or content is invalid"));
    }
    Ok(s.into())
}
fn reference(v: &Value) -> Result<String, ProjectionError> {
    namespace(&v["namespace"])?;
    code(&v["code"], 256)
}
fn text(v: &Value, ns: &str, max: usize) -> Result<String, ProjectionError> {
    let default = string(&v["default"], "localized text")?;
    let translations = v["translations"]
        .as_object()
        .ok_or_else(|| error("translations", "Invalid language map"))?;
    if translations
        .keys()
        .any(|k| ns != "bam-masterdata" || k != "de")
    {
        return Err(error(
            "translations",
            "No verified native rendering for the selected source language",
        ));
    }
    let result = if ns == "bam-masterdata" && !default.contains("//") {
        match translations
            .get("de")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            Some(de) => format!("{default}//{de}"),
            None => default.into(),
        }
    } else {
        default.into()
    };
    if result.chars().count() > max || result.contains('\0') {
        return Err(error(
            "localized text",
            "Text exceeds the native field constraint",
        ));
    }
    Ok(result)
}
fn owner(v: &Value) -> Result<String, ProjectionError> {
    let kind = string(&v["kind"], "owner kind")?;
    if !matches!(kind, "object" | "collection" | "dataset") {
        return Err(error("owner kind", "Unsupported native entity kind"));
    }
    Ok(format!("{kind}:{}", reference(v)?))
}
fn optional_ref(v: &Value) -> Result<Option<String>, ProjectionError> {
    if v.is_null() {
        Ok(None)
    } else {
        reference(v).map(Some)
    }
}
fn optional_bool(v: &Value, path: &str) -> Result<Value, ProjectionError> {
    if v.is_null() || v.is_boolean() {
        Ok(v.clone())
    } else {
        Err(error(path, "No verified native Boolean constraint mapping"))
    }
}
fn ordinal(v: &Value) -> Result<Value, ProjectionError> {
    if v.is_null()
        || v.as_i64()
            .is_some_and(|n| (1..=i64::from(i32::MAX)).contains(&n))
    {
        Ok(v.clone())
    } else {
        Err(error(
            "ordinal",
            "Native ordering requires a positive integer or an unspecified value",
        ))
    }
}
fn raw(v: &Value) -> Result<(), ProjectionError> {
    if v["rawMetadata"]
        .as_array()
        .is_some_and(|items| items.iter().any(|m| m["required"] == true))
    {
        return Err(error(
            "rawMetadata",
            "Required source annotations need a registered native mapping",
        ));
    }
    Ok(())
}
struct Projection {
    values: Vec<TargetDefinition>,
    keys: BTreeSet<DefinitionKey>,
}
impl Projection {
    fn add(
        &mut self,
        kind: DefinitionKind,
        code: String,
        owner: Option<String>,
        native: Value,
        constraints: Constraints,
    ) -> Result<(), ProjectionError> {
        let key = DefinitionKey { kind, code, owner };
        if !self.keys.insert(key.clone()) {
            return Err(error(
                &key.code,
                "Source namespaces collide in the native identity domain",
            ));
        }
        if self.values.len() >= 65_536 {
            return Err(error(
                "definitions",
                "Native projection exceeds the bounded definition count",
            ));
        }
        self.values.push(TargetDefinition {
            key,
            native,
            constraints,
        });
        Ok(())
    }
}
pub fn project(
    bundle: &ModelBundle,
    semantics: SourceSemantics,
) -> Result<Vec<TargetDefinition>, ProjectionError> {
    let ns = match semantics {
        SourceSemantics::NativeDeclarations => "openbis",
        SourceSemantics::BamV0 => "bam-masterdata",
    };
    for capability in &bundle.required_capabilities {
        if !matches!(
            capability.0.as_str(),
            "openmis.model/base/1"
                | "openmis.model/units-pint/1"
                | "openmis.model/multiple-values/1"
                | "openmis.model/json/1"
                | "openmis.model/object-reference/1"
                | "openmis.model/native-constraints/1"
                | "openmis.bam/date-range-validation/1"
        ) {
            return Err(error(
                "requiredCapabilities",
                "No verified native implementation of a required capability",
            ));
        }
    }
    let body = serde_json::to_value(bundle)
        .map_err(|_| error("bundle", "Invalid declarative artifact"))?;
    raw(&body)?;
    let definitions = &body["definitions"];
    let entries = |name: &str| {
        definitions[name]
            .as_array()
            .ok_or_else(|| error(name, "Missing definition array"))
    };
    let mut result = Projection {
        values: vec![],
        keys: BTreeSet::new(),
    };
    let mut behaviors = BTreeMap::new();
    for b in entries("behaviorReferences")? {
        raw(b)?;
        let code = reference(&b["ref"])?;
        let name = string(&b["sourceReference"], &code)?;
        let digest = string(&b["sourceCodeDigest"]["value"], &code)?;
        if name != code
            || name.chars().count() > 200
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(error(&code, "Invalid native behavior identity"));
        }
        if behaviors
            .insert(code.clone(), (name.to_owned(), digest.to_owned()))
            .is_some()
        {
            return Err(error(&code, "Ambiguous native behavior"));
        }
        if name != super::bam_behaviors::DATE_RANGE_NAME
            || digest != super::bam_behaviors::DATE_RANGE_SHA256
            || b["kind"] != "entity_validation"
        {
            return Err(error(
                &code,
                "No verified native implementation for this behavior",
            ));
        }
        result.add(
            DefinitionKind::Behavior,
            code,
            None,
            json!({"name":name,"kind":b["kind"],"source_sha256":digest,"available":true}),
            Constraints {
                behavior_digest: Some(digest.into()),
                ..Constraints::default()
            },
        )?;
    }
    let behavior = |v: &Value| -> Result<(Option<String>, Option<String>), ProjectionError> {
        if v.is_null() {
            return Ok((None, None));
        }
        let code = reference(v)?;
        let (name, digest) = behaviors
            .get(&code)
            .ok_or_else(|| error(&code, "Missing declared behavior"))?;
        Ok((Some(name.clone()), Some(digest.clone())))
    };
    for t in entries("entityTypes")? {
        raw(t)?;
        let code = reference(&t["ref"])?;
        let kind = match string(&t["ref"]["kind"], &code)? {
            "object" => DefinitionKind::Object,
            "collection" => DefinitionKind::Collection,
            "dataset" => DefinitionKind::Dataset,
            _ => return Err(error(&code, "Unknown native type kind")),
        };
        let (script, digest) = behavior(&t["validationBehavior"])?;
        if script.is_some() && kind != DefinitionKind::Collection {
            return Err(error(
                &code,
                "The verified date-range behavior requires a collection type",
            ));
        }
        let mut native =
            json!({"description":text(&t["description"],ns,2000)?,"validation_behavior":script});
        if kind == DefinitionKind::Object {
            let generated = &t["generatedCode"];
            if !generated["behavior"].is_null() {
                return Err(error(
                    &code,
                    "Generated-code plugins have no verified native equivalent",
                ));
            }
            native["auto_generate"] = generated["autoGenerate"].clone();
            native["prefix"] = json!(code_value(&generated["prefix"], 256, &code)?);
        }
        if kind == DefinitionKind::Dataset {
            for (field, max) in [("mainFilePath", 1000), ("mainFilePattern", 300)] {
                let value = &t["datasetPresentation"][field];
                if !value.is_null()
                    && value
                        .as_str()
                        .is_none_or(|s| s.chars().count() > max || s.contains('\0'))
                {
                    return Err(error(
                        &code,
                        "Native dataset presentation field exceeds its constraint",
                    ));
                }
            }
            native["main_path"] = t["datasetPresentation"]["mainFilePath"].clone();
            native["main_pattern"] = t["datasetPresentation"]["mainFilePattern"].clone();
        }
        result.add(
            kind,
            code,
            None,
            native,
            Constraints {
                behavior_digest: digest,
                ..Constraints::default()
            },
        )?;
    }
    let mut properties = BTreeMap::new();
    for p in entries("propertyDefinitions")? {
        raw(p)?;
        let code = reference(&p["ref"])?;
        let datatype = string(&p["dataType"], &code)?;
        let datatype = if datatype == "OBJECT" {
            "SAMPLE"
        } else {
            datatype
        };
        let multiple = p["multiplicity"]["mode"] == "multiple";
        let m = &p["multiplicity"];
        let set = multiple && matches!(datatype, "SAMPLE" | "CONTROLLEDVOCABULARY");
        if m["uniqueItems"] != set
            || !m["maxItems"].is_null()
            || !(m["minItems"].is_null() || multiple && m["minItems"] == 0)
            || m["itemNullable"] != (multiple && !set)
        {
            return Err(error(
                &code,
                "Multiplicity constraints exceed verified native semantics",
            ));
        }
        let (datatype, native_multiple) = if multiple {
            match datatype {
                "INTEGER" => ("ARRAY_INTEGER", false),
                "REAL" => ("ARRAY_REAL", false),
                "VARCHAR" => ("ARRAY_STRING", false),
                "TIMESTAMP" => ("ARRAY_TIMESTAMP", false),
                "SAMPLE" | "CONTROLLEDVOCABULARY" => (datatype, true),
                _ => {
                    return Err(error(
                        &code,
                        "No verified native collection representation for this datatype",
                    ));
                }
            }
        } else {
            (datatype, false)
        };
        if !p["units"].is_null()
            && (p["units"]["sourceSyntax"] != "pint"
                || p["units"]["labelIncludesUnits"] != true
                || p["units"]["valueConversion"] != "none")
        {
            return Err(error(
                &code,
                "Unit semantics require a verified source mapping",
            ));
        }
        let target = optional_ref(&p["referenceTarget"])?;
        let vocabulary = optional_ref(&p["vocabulary"])?;
        let mut metadata = serde_json::Map::new();
        for item in p["nativeMetadata"]
            .as_array()
            .ok_or_else(|| error(&code, "Invalid native metadata"))?
        {
            if item["namespace"] != "openbis" {
                return Err(error(&code, "Unknown native metadata namespace"));
            }
            let key = string(&item["key"], &code)?;
            if metadata.insert(key.into(), item["value"].clone()).is_some() {
                return Err(error(&code, "Duplicate native metadata key"));
            }
        }
        let widget = match p["widget"].as_str() {
            Some("default") => None,
            Some("word_processor") => Some("Word Processor"),
            Some("spreadsheet") => Some("Spreadsheet"),
            _ => return Err(error(&code, "Unknown native property widget")),
        };
        if metadata.get("custom_widget").and_then(Value::as_str) != widget {
            return Err(error(
                &code,
                "Declared widget and native property metadata disagree",
            ));
        }
        if metadata.values().any(|v| !v.is_string()) {
            return Err(error(
                &code,
                "Native property metadata requires string values",
            ));
        }
        let constraints = Constraints {
            datatype: Some(datatype.into()),
            multiple: Some(native_multiple),
            reference_target: target.clone(),
            vocabulary: vocabulary.clone(),
            ..Constraints::default()
        };
        let native = json!({"label":text(&p["label"],ns,128)?,"description":text(&p["description"],ns,2000)?,"data_type":datatype,"multiple":native_multiple,"reference_target":target,"vocabulary":vocabulary,"metadata":metadata});
        properties.insert(code.clone(), (constraints.clone(), p));
        result.add(DefinitionKind::Property, code, None, native, constraints)?;
    }
    for a in entries("propertyAssignments")? {
        raw(a)?;
        let code = reference(&a["property"])?;
        let owner = owner(&a["ownerType"])?;
        let (property, p) = properties.get(&code).ok_or_else(|| {
            error(
                &code,
                "Property assignment requires a resolved property definition",
            )
        })?;
        let (script, digest) = behavior(&p["dynamicBehavior"])?;
        if script.is_some() {
            return Err(error(
                &code,
                "No dynamic-property behavior has a verified implementation",
            ));
        }
        let native = json!({"required":a["required"],"visible_in_edit":a["visibleInEdit"],"section":text(&a["section"],ns,2000)?,"ordinal":ordinal(&a["ordinal"])?,"unique":optional_bool(&a["uniqueness"]["nativeValue"],&code)?,"internal":optional_bool(&a["internalAssignment"]["nativeValue"],&code)?,"dynamic_behavior":script,"show_raw_value":ns=="bam-masterdata"});
        let constraints = Constraints {
            required: a["required"] == true,
            behavior_digest: digest,
            ..property.clone()
        };
        result.add(
            DefinitionKind::Assignment,
            code,
            Some(owner),
            native,
            constraints,
        )?;
    }
    for v in entries("vocabularies")? {
        raw(v)?;
        let code = reference(&v["ref"])?;
        if !v["urlTemplate"].is_null()
            && v["urlTemplate"]
                .as_str()
                .is_none_or(|s| s.chars().count() > 250 || s.contains('\0'))
        {
            return Err(error(&code, "Invalid native vocabulary URL template"));
        }
        result.add(
            DefinitionKind::Vocabulary,
            code,
            None,
            json!({"description":text(&v["description"],ns,2000)?,"url_template":v["urlTemplate"]}),
            Constraints::default(),
        )?;
    }
    for t in entries("vocabularyTerms")? {
        raw(t)?;
        let parent = reference(&t["vocabulary"])?;
        result.add(DefinitionKind::Term,code(&t["code"],50)?,Some(parent),json!({"label":text(&t["label"],ns,128)?,"description":text(&t["description"],ns,2000)?,"official":t["official"],"ordinal":ordinal(&t["ordinal"])?}),Constraints::default())?;
    }
    let assignments: BTreeMap<_, _> = result
        .values
        .iter()
        .filter(|d| d.key.kind == DefinitionKind::Assignment)
        .map(|d| ((&d.key.owner, &d.key.code), d))
        .collect();
    for t in result.values.iter().filter(|d| {
        d.key.kind == DefinitionKind::Collection && d.constraints.behavior_digest.is_some()
    }) {
        let owner = Some(format!("collection:{}", t.key.code));
        for code in ["START_DATE", "END_DATE"] {
            let code = code.to_owned();
            let a = assignments.get(&(&owner, &code)).ok_or_else(|| {
                error(
                    &t.key.code,
                    "Date-range behavior requires both timestamp assignments",
                )
            })?;
            if a.constraints.datatype.as_deref() != Some("TIMESTAMP")
                || a.constraints.multiple != Some(false)
            {
                return Err(error(
                    &t.key.code,
                    "Date-range behavior requires scalar timestamps",
                ));
            }
        }
    }
    Ok(result.values)
}
fn code_value(v: &Value, max: usize, path: &str) -> Result<String, ProjectionError> {
    let text = string(v, path)?;
    if text.chars().count() > max || text.contains('\0') {
        return Err(error(path, "Invalid native prefix"));
    }
    Ok(text.into())
}
