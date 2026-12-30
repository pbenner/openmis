//! Validate the adapter projection before reserving native sequence values.
use super::{fields::*, *};
use crate::openbis_7_0::bam_behaviors::{DATE_RANGE_NAME, DATE_RANGE_SHA256};
use openmis_domain::metadata::preview::Constraints;
use serde_json::Value;

fn bounded(s: &str, max: usize) -> Result<(), MutationError> {
    if s.contains('\0') || s.chars().count() > max {
        Err(MutationError::Invalid)
    } else {
        Ok(())
    }
}
pub(super) fn definition(d: &TargetDefinition) -> Result<(), MutationError> {
    bounded(
        &d.key.code,
        if d.key.kind == DefinitionKind::Term {
            50
        } else {
            256
        },
    )?;
    let v = &d.native;
    if d.key.kind != DefinitionKind::Behavior && d.key.kind != DefinitionKind::Assignment {
        bounded(text(v, "description")?, 2000)?;
    }
    let expected = match d.key.kind {
        DefinitionKind::Property => {
            bounded(text(v, "label")?, 128)?;
            let datatype = text(v, "data_type")?;
            if !matches!(
                datatype,
                "VARCHAR"
                    | "MULTILINE_VARCHAR"
                    | "INTEGER"
                    | "REAL"
                    | "BOOLEAN"
                    | "TIMESTAMP"
                    | "XML"
                    | "JSON"
                    | "HYPERLINK"
                    | "SAMPLE"
                    | "CONTROLLEDVOCABULARY"
                    | "ARRAY_INTEGER"
                    | "ARRAY_REAL"
                    | "ARRAY_STRING"
                    | "ARRAY_TIMESTAMP"
            ) {
                return Err(MutationError::Unsupported);
            }
            let reference = optional(v, "reference_target")?;
            let vocabulary = optional(v, "vocabulary")?;
            let multiple = flag(v, "multiple")?;
            if vocabulary.is_some() != (datatype == "CONTROLLEDVOCABULARY")
                || reference.is_some() && datatype != "SAMPLE"
                || multiple && !matches!(datatype, "SAMPLE" | "CONTROLLEDVOCABULARY")
            {
                return Err(MutationError::Invalid);
            }
            for value in [reference, vocabulary].into_iter().flatten() {
                bounded(value, 256)?;
            }
            let metadata = v["metadata"].as_object().ok_or(MutationError::Invalid)?;
            for (key, value) in metadata {
                bounded(key, 1024 * 1024)?;
                bounded(value.as_str().ok_or(MutationError::Invalid)?, 1024 * 1024)?;
            }
            Constraints {
                datatype: Some(datatype.into()),
                multiple: Some(multiple),
                reference_target: reference.map(str::to_owned),
                vocabulary: vocabulary.map(str::to_owned),
                ..Constraints::default()
            }
        }
        DefinitionKind::Assignment => {
            bounded(owner(&d.key)?.1, 256)?;
            bounded(text(v, "section")?, 2000)?;
            ordinal(v)?;
            optional_flag(v, "unique")?;
            flag(v, "visible_in_edit")?;
            flag(v, "show_raw_value")?;
            if d.constraints.required != flag(v, "required")?
                || d.constraints.behavior_digest.is_some()
            {
                return Err(MutationError::Invalid);
            }
            return Ok(());
        }
        DefinitionKind::Object | DefinitionKind::Collection | DefinitionKind::Dataset => {
            if d.key.kind == DefinitionKind::Object {
                flag(v, "auto_generate")?;
                bounded(text(v, "prefix")?, 256)?;
            }
            if d.key.kind == DefinitionKind::Dataset {
                for (field, limit) in [("main_path", 1000), ("main_pattern", 300)] {
                    if let Some(s) = optional(v, field)? {
                        bounded(s, limit)?;
                    }
                }
            }
            let behavior = optional(v, "validation_behavior")?;
            if behavior
                .is_some_and(|b| b != DATE_RANGE_NAME || d.key.kind != DefinitionKind::Collection)
            {
                return Err(MutationError::Unsupported);
            }
            Constraints {
                behavior_digest: behavior.map(|_| DATE_RANGE_SHA256.into()),
                ..Constraints::default()
            }
        }
        DefinitionKind::Vocabulary => {
            if let Some(url) = optional(v, "url_template")? {
                bounded(url, 250)?;
            }
            Constraints::default()
        }
        DefinitionKind::Term => {
            bounded(d.key.owner.as_deref().ok_or(MutationError::Invalid)?, 256)?;
            bounded(text(v, "label")?, 128)?;
            flag(v, "official")?;
            ordinal(v)?;
            Constraints::default()
        }
        DefinitionKind::Behavior => {
            if d.key.code != DATE_RANGE_NAME
                || v["name"] != DATE_RANGE_NAME
                || v["kind"] != "entity_validation"
                || v["source_sha256"] != DATE_RANGE_SHA256
                || v["available"] != true
            {
                return Err(MutationError::Unsupported);
            }
            Constraints {
                behavior_digest: Some(DATE_RANGE_SHA256.into()),
                ..Constraints::default()
            }
        }
    };
    if d.constraints != expected {
        return Err(MutationError::Invalid);
    }
    Ok(())
}
pub(super) fn bindings(desired: &[TargetDefinition]) -> Result<(), MutationError> {
    let definitions: BTreeMap<_, _> = desired.iter().map(|d| (&d.key, d)).collect();
    for d in desired {
        if d.key.kind == DefinitionKind::Assignment {
            let key = DefinitionKey {
                kind: DefinitionKind::Property,
                code: d.key.code.clone(),
                owner: None,
            };
            if let Some(property) = definitions.get(&key) {
                let mut expected = property.constraints.clone();
                expected.required = d.constraints.required;
                if expected != d.constraints {
                    return Err(MutationError::Invalid);
                }
            }
        }
        if d.native
            .get("validation_behavior")
            .is_some_and(|v| !v.is_null())
        {
            let rule = DefinitionKey {
                kind: DefinitionKind::Behavior,
                code: DATE_RANGE_NAME.into(),
                owner: None,
            };
            if !definitions.contains_key(&rule) {
                return Err(MutationError::Unsupported);
            }
            for code in ["START_DATE", "END_DATE"] {
                let key = DefinitionKey {
                    kind: DefinitionKind::Assignment,
                    code: code.into(),
                    owner: Some(format!("collection:{}", d.key.code)),
                };
                let a = definitions.get(&key).ok_or(MutationError::Unsupported)?;
                if a.constraints.datatype.as_deref() != Some("TIMESTAMP")
                    || a.constraints.multiple != Some(false)
                    || a.native["dynamic_behavior"] != Value::Null
                {
                    return Err(MutationError::Unsupported);
                }
            }
        }
    }
    Ok(())
}
