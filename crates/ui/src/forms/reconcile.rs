//! Explicit reconciliation against newly authorized definitions and record values.
use super::{
    model::{Field, Input, InputMode},
    save::Draft,
};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Property(String),
    Placement,
    Description,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Latest,
    Local,
}
#[derive(Clone)]
pub struct Row {
    pub key: Key,
    pub label: String,
    pub latest: String,
    pub local: String,
}
#[derive(Clone)]
pub struct Review {
    latest: Draft,
    retained: BTreeMap<String, Input>,
    placement: Option<dto::Placement>,
    pub rows: Vec<Row>,
    pub discarded: bool,
}
fn compatible(old: &Field, new: &Field) -> bool {
    old.visible
        && old.editable
        && new.visible
        && new.editable
        && old.datatype == new.datatype
        && old.multivalued == new.multivalued
        && old.vocabulary == new.vocabulary
        && old.reference_type == new.reference_type
}
fn input_text(input: &Input, array: bool) -> String {
    if input.mode == InputMode::Unset {
        return "Unset".into();
    }
    if array {
        serde_json::to_string_pretty(
            &input
                .items
                .iter()
                .map(|item| {
                    if item.is_null {
                        None
                    } else {
                        Some(item.text.as_str())
                    }
                })
                .collect::<Vec<_>>(),
        )
        .unwrap_or_default()
    } else if input.text.is_empty() {
        "\"\" (empty text)".into()
    } else {
        input.text.clone()
    }
}
pub(super) fn place_text(value: Option<&dto::Placement>) -> String {
    match value {
        Some(value) => format!(
            "{}{}",
            crate::records::placement_label(&value.kind),
            match &value.parent_id {
                Presence::Present(id) => format!(" · {}", id.0),
                _ => String::new(),
            }
        ),
        None => "No destination".into(),
    }
}
impl Review {
    /// Callers must check current access to retained references and destinations first.
    pub fn new(local: Draft, latest: Draft, allowed: &BTreeSet<Key>) -> Result<Self, &'static str> {
        let old = local
            .original
            .as_ref()
            .ok_or("Only existing records can be reconciled.")?;
        let new = latest
            .original
            .as_ref()
            .ok_or("The latest record is unavailable.")?;
        if old.id != new.id
            || old.kind != new.kind
            || old.type_code != new.type_code
            || local.model.process_context != latest.model.process_context
        {
            return Err("The record or process binding changed. Reopen its current form.");
        }
        let mut rows = Vec::new();
        let mut retained = BTreeMap::new();
        let mut discarded = false;
        for (code, input) in &local.inputs {
            if input.mode == InputMode::Unchanged {
                continue;
            }
            let key = Key::Property(code.clone());
            let fields = local.model.field(code).zip(latest.model.field(code));
            if let Some((old, new)) = fields.filter(|(old, new)| compatible(old, new))
                && allowed.contains(&key)
            {
                let current = &latest.inputs[code];
                let current_text = match latest
                    .original
                    .as_ref()
                    .and_then(|r| r.properties.0.get(code))
                {
                    None => "Absent".into(),
                    Some(Nullable::Null) => "Unset".into(),
                    Some(Nullable::Value(_)) => input_text(current, new.array),
                };
                rows.push(Row {
                    key,
                    label: new.label.clone(),
                    latest: current_text,
                    local: input_text(input, old.array),
                });
                retained.insert(code.clone(), input.clone());
            } else {
                discarded = true;
            }
        }
        let original_place = match &old.placement {
            Presence::Present(Nullable::Value(p)) => Some(p),
            _ => None,
        };
        let placement = if local.placement.as_ref() != original_place {
            if allowed.contains(&Key::Placement)
                && local
                    .placement
                    .as_ref()
                    .is_some_and(|p| latest.model.placements.contains(&p.kind))
            {
                rows.push(Row {
                    key: Key::Placement,
                    label: "Destination".into(),
                    latest: place_text(latest.placement.as_ref()),
                    local: place_text(local.placement.as_ref()),
                });
                local.placement
            } else {
                discarded = true;
                None
            }
        } else {
            None
        };
        Ok(Self {
            latest,
            retained,
            placement,
            rows,
            discarded,
        })
    }
    pub fn resolve(&self, choices: &BTreeMap<Key, Choice>) -> Result<Draft, &'static str> {
        if choices.len() != self.rows.len()
            || self.rows.iter().any(|r| !choices.contains_key(&r.key))
        {
            return Err("Choose which value to use for every retained input.");
        }
        let mut draft = self.latest.clone();
        for (key, choice) in choices {
            if *choice == Choice::Local {
                match key {
                    Key::Property(code) => {
                        draft
                            .inputs
                            .insert(code.clone(), self.retained[code].clone());
                    }
                    Key::Placement => draft.placement = self.placement.clone(),
                    Key::Description => return Err("This field is not part of this form."),
                }
            }
        }
        Ok(draft)
    }
}

/// Determine which local edits are still accessible without retaining old hidden values.
pub async fn authorized(
    client: &crate::transport::Client,
    local: &Draft,
    latest: &Draft,
) -> Result<BTreeSet<Key>, crate::transport::UiError> {
    let mut allowed = BTreeSet::new();
    for (code, input) in &local.inputs {
        if input.mode == InputMode::Unchanged {
            continue;
        }
        let Some((old, new)) = local
            .model
            .field(code)
            .zip(latest.model.field(code))
            .filter(|(old, new)| compatible(old, new))
        else {
            continue;
        };
        let mut accessible = true;
        if old.scalar_kind == "object" && input.mode == InputMode::Value {
            let ids: Vec<_> = if new.array {
                input
                    .items
                    .iter()
                    .filter(|v| !v.is_null)
                    .map(|v| v.text.as_str())
                    .collect()
            } else {
                vec![input.text.as_str()]
            };
            for id in ids {
                if !access(client, &dto::EntityKind::Objects, id).await? {
                    accessible = false;
                    break;
                }
            }
        }
        if accessible {
            allowed.insert(Key::Property(code.clone()));
        }
    }
    if let Some(p) = &local.placement {
        let accessible = match (crate::records::parent_kind(&p.kind), &p.parent_id) {
            (Some(kind), Presence::Present(id)) => access(client, &kind, &id.0).await?,
            (None, Presence::Missing) if p.kind == dto::PlacementKind::Shared => true,
            _ => false,
        };
        if accessible {
            allowed.insert(Key::Placement);
        }
    }
    Ok(allowed)
}
pub(crate) async fn access(
    client: &crate::transport::Client,
    kind: &dto::EntityKind,
    id: &str,
) -> Result<bool, crate::transport::UiError> {
    use crate::transport::UiError;
    if id.is_empty() {
        return Ok(false);
    }
    match client.get_entity(kind, id).await {
        Ok(record) if record.kind == *kind && record.id.0 == id => Ok(true),
        Ok(_) => Err(UiError::Protocol),
        Err(UiError::Problem(p)) if matches!(p.status.as_u64(), Some(403 | 404)) => Ok(false),
        Err(e) => Err(e),
    }
}
