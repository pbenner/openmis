use super::*;
use serde_json::Value;
pub(super) fn owner(key: &DefinitionKey) -> Result<(&str, &str), MutationError> {
    let (kind, code) = key
        .owner
        .as_deref()
        .and_then(|o| o.split_once(':'))
        .ok_or(MutationError::Invalid)?;
    if !matches!(kind, "object" | "collection" | "dataset") || code.is_empty() {
        return Err(MutationError::Invalid);
    }
    Ok((kind, code))
}
pub(super) fn sequence(key: &DefinitionKey) -> Result<NativeSequence, MutationError> {
    Ok(match key.kind {
        DefinitionKind::Object => NativeSequence::ObjectType,
        DefinitionKind::Collection => NativeSequence::CollectionType,
        DefinitionKind::Dataset => NativeSequence::DatasetType,
        DefinitionKind::Property => NativeSequence::PropertyType,
        DefinitionKind::Vocabulary => NativeSequence::Vocabulary,
        DefinitionKind::Term => NativeSequence::VocabularyTerm,
        DefinitionKind::Assignment => match owner(key)?.0 {
            "object" => NativeSequence::ObjectAssignment,
            "collection" => NativeSequence::CollectionAssignment,
            "dataset" => NativeSequence::DatasetAssignment,
            _ => return Err(MutationError::Invalid),
        },
        DefinitionKind::Behavior => return Err(MutationError::Unsupported),
    })
}
pub(super) fn order(change: &Change) -> (u8, u8) {
    let kind = match change.key.kind {
        DefinitionKind::Vocabulary => 0,
        DefinitionKind::Object | DefinitionKind::Collection | DefinitionKind::Dataset => 1,
        DefinitionKind::Property => 2,
        DefinitionKind::Term => 3,
        DefinitionKind::Assignment => 4,
        DefinitionKind::Behavior => 5,
    };
    (
        match change.kind {
            ChangeKind::Addition => 0,
            ChangeKind::Update => 1,
            ChangeKind::Removal => 2,
            ChangeKind::Equivalent => 3,
        },
        if change.kind == ChangeKind::Removal {
            5 - kind
        } else {
            kind
        },
    )
}
pub(super) fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, MutationError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or(MutationError::Invalid)
}
pub(super) fn optional<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, MutationError> {
    match v.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        _ => Err(MutationError::Invalid),
    }
}
pub(super) fn flag(v: &Value, key: &str) -> Result<bool, MutationError> {
    v.get(key)
        .and_then(Value::as_bool)
        .ok_or(MutationError::Invalid)
}
pub(super) fn optional_flag(v: &Value, key: &str) -> Result<Option<bool>, MutationError> {
    match v.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        _ => Err(MutationError::Invalid),
    }
}
pub(super) fn ordinal(v: &Value) -> Result<Option<i64>, MutationError> {
    match v.get("ordinal") {
        Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_i64()
            .filter(|n| (1..=i64::from(i32::MAX)).contains(n))
            .map(Some)
            .ok_or(MutationError::Invalid),
        _ => Err(MutationError::Invalid),
    }
}
pub(super) fn validate(d: &TargetDefinition) -> Result<(), MutationError> {
    let keys: &[&str] = match d.key.kind {
        DefinitionKind::Object => &[
            "description",
            "validation_behavior",
            "auto_generate",
            "prefix",
        ],
        DefinitionKind::Collection => &["description", "validation_behavior"],
        DefinitionKind::Dataset => &[
            "description",
            "validation_behavior",
            "main_path",
            "main_pattern",
        ],
        DefinitionKind::Property => &[
            "label",
            "description",
            "data_type",
            "multiple",
            "reference_target",
            "vocabulary",
            "metadata",
        ],
        DefinitionKind::Vocabulary => &["description", "url_template"],
        DefinitionKind::Term => &["label", "description", "official", "ordinal"],
        DefinitionKind::Assignment => &[
            "required",
            "visible_in_edit",
            "section",
            "ordinal",
            "unique",
            "internal",
            "dynamic_behavior",
            "show_raw_value",
        ],
        DefinitionKind::Behavior => &["name", "kind", "source_sha256", "available"],
    };
    let object = d.native.as_object().ok_or(MutationError::Invalid)?;
    if object.len() != keys.len()
        || keys.iter().any(|k| !object.contains_key(*k))
        || d.key.code.is_empty()
        || d.key.code.contains('\0')
        || d.key.code.len() > 512
    {
        return Err(MutationError::Invalid);
    }
    if d.key.kind == DefinitionKind::Assignment {
        owner(&d.key)?;
        optional_flag(&d.native, "internal")?;
        if optional(&d.native, "dynamic_behavior")?.is_some() {
            return Err(MutationError::Unsupported);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unique_assignment_cannot_enable_an_unverified_dynamic_script() {
        let mut assignment = TargetDefinition {
            key: DefinitionKey {
                kind: DefinitionKind::Assignment,
                owner: Some("object:SPECIMEN".into()),
                code: "SERIAL".into(),
            },
            native: json!({
                "required": false, "visible_in_edit": true, "section": "Specimen",
                "ordinal": 1, "unique": true, "internal": false,
                "dynamic_behavior": null, "show_raw_value": false
            }),
            constraints: Default::default(),
        };
        validate(&assignment).unwrap();
        assignment.native["dynamic_behavior"] = json!("generate_serial");
        assert!(matches!(
            validate(&assignment),
            Err(MutationError::Unsupported)
        ));
    }
}
