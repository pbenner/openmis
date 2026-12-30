//! Compare a selected workflow's source definitions to the retained native
//! snapshot, without scanning unrelated research records for activation impact.
use super::*;
use openmis_domain::metadata::preview::DefinitionKind;

pub async fn compatible_in(
    c: &mut PgConnection,
    desired: &[TargetDefinition],
    max_bytes: usize,
) -> Result<bool, ReadError> {
    if desired.is_empty()
        || desired.len() > 65536
        || !(1024..=64 * 1024 * 1024).contains(&max_bytes)
        || serde_json::to_vec(desired)
            .map_err(|_| ReadError::Invalid)?
            .len()
            > max_bytes
    {
        return Err(ReadError::Capacity);
    }
    let keys: BTreeSet<_> = desired.iter().map(|d| &d.key).collect();
    if keys.len() != desired.len() {
        return Err(ReadError::Invalid);
    }
    let cells = snapshot::load(c, &keys, max_bytes).await?;
    Ok(desired.iter().all(|wanted| {
        cells
            .get(&wanted.key)
            .and_then(|cell| cell.current.as_ref())
            .is_some_and(|current| compatible(wanted, current))
    }))
}
fn compatible(wanted: &TargetDefinition, current: &TargetDefinition) -> bool {
    if wanted.key != current.key {
        return false;
    }
    let mut expected = wanted.constraints.clone();
    let mut observed = current.constraints.clone();
    // Native requiredness and source/node requiredness are accumulated by the
    // submission validator. Either may be stronger without changing storage.
    expected.required = false;
    observed.required = false;
    if expected != observed {
        return false;
    }
    let (Some(expected), Some(observed)) = (wanted.native.as_object(), current.native.as_object())
    else {
        return false;
    };
    expected.iter().all(|(key, value)| {
        if matches!(
            key.as_str(),
            "description"
                | "label"
                | "section"
                | "ordinal"
                | "show_raw_value"
                | "visible_in_edit"
                | "required"
        ) {
            return true;
        }
        if value.is_null() && matches!(key.as_str(), "unique" | "internal") {
            return true;
        }
        if key == "unique"
            && value == false
            && observed.get(key) == Some(&serde_json::Value::Bool(true))
        {
            return true;
        }
        if wanted.key.kind == DefinitionKind::Term
            && key == "official"
            && value == false
            && observed.get(key) == Some(&serde_json::Value::Bool(true))
        {
            return true;
        }
        observed.get(key) == Some(value)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::metadata::preview::{Constraints, DefinitionKey};
    use serde_json::json;
    #[test]
    fn presentation_and_stronger_native_rules_do_not_hide_storage_or_behavior_drift() {
        let source = TargetDefinition {
            key: DefinitionKey {
                kind: DefinitionKind::Assignment,
                code: "SCORE".into(),
                owner: Some("object:SPECIMEN".into()),
            },
            native: json!({"required":true,"unique":false,"section":"Input","ordinal":null,"dynamic_behavior":null}),
            constraints: Constraints {
                datatype: Some("INTEGER".into()),
                required: true,
                ..Default::default()
            },
        };
        let mut current = source.clone();
        current.native["required"] = json!(false);
        current.native["unique"] = json!(true);
        current.native["section"] = json!("Localized section");
        current.constraints.required = false;
        assert!(compatible(&source, &current));
        current.constraints.datatype = Some("REAL".into());
        assert!(!compatible(&source, &current));
        current.constraints.datatype = Some("INTEGER".into());
        current.native["dynamic_behavior"] = json!("unexpected script");
        assert!(!compatible(&source, &current));
    }
}
