//! Derive presentation from canonical definitions, never from guessed defaults.
pub use super::values::{Input, InputMode, ItemInput};
use super::{guidance, metadata, values};
use crate::processes::Metadata;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::collections::{BTreeMap, BTreeSet};

pub struct Guidance<'a> {
    pub process: &'a dto::ProcessDefinition,
    pub context: &'a dto::ProcessSubmissionContext,
    pub metadata: &'a Metadata,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub code: String,
    pub label: String,
    pub help: String,
    pub section: Option<String>,
    pub unit: Option<String>,
    pub vocabulary: Option<String>,
    pub reference_type: Option<String>,
    pub datatype: String,
    pub multivalued: bool,
    pub required: bool,
    pub source_required: bool,
    pub process_required: bool,
    pub editable: bool,
    pub visible: bool,
    pub generated: bool,
    pub managed: bool,
    pub(crate) scalar_kind: &'static str,
    pub array: bool,
}
impl Field {
    pub fn format_value(
        &self,
        value: &Presence<Nullable<dto::PropertyValue>>,
    ) -> Result<Input, &'static str> {
        values::format(self, value)
    }
    pub fn parse_input(
        &self,
        input: &Input,
    ) -> Result<Presence<Nullable<dto::PropertyValue>>, &'static str> {
        values::parse(self, input)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct FormModel {
    pub kind: dto::EntityKind,
    pub type_code: String,
    pub type_revision: dto::Revision,
    pub label: String,
    pub fields: Vec<Field>,
    pub generated_code: bool,
    pub code_prefix: Option<String>,
    /// Structurally valid placements; destination authorization is a separate API check.
    pub placements: Vec<dto::PlacementKind>,
    pub process_context: Option<dto::ProcessSubmissionContext>,
}
fn optional<T: Clone>(v: &Presence<T>) -> Option<T> {
    match v {
        Presence::Present(v) => Some(v.clone()),
        Presence::Missing => None,
    }
}
fn nullable<T: Clone>(v: &Presence<Nullable<T>>) -> Option<T> {
    match v {
        Presence::Present(Nullable::Value(v)) => Some(v.clone()),
        _ => None,
    }
}
impl FormModel {
    pub fn field(&self, code: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.code == code)
    }
    pub fn derive(
        definition: &dto::EntityType,
        properties: &[dto::PropertyDefinition],
        guidance: Option<Guidance<'_>>,
    ) -> Result<Self, &'static str> {
        let meta = metadata::object(&definition.native_metadata)?;
        let options = match meta.get("object_options") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Object(o)) => Some(o),
            _ => return Err("The native identifier settings are invalid."),
        };
        let generated_code =
            metadata::boolean(options.and_then(|o| o.get("auto_generated_code")), false)?;
        let code_prefix = metadata::text(options.and_then(|o| o.get("generated_code_prefix")))?;
        if definition
            .required_behaviors
            .iter()
            .any(|b| b == "generated_code")
            != generated_code
        {
            return Err("The native identifier requirements are inconsistent.");
        }
        let mut by_code = BTreeMap::new();
        for p in properties {
            if by_code.insert(p.code.as_str(), p).is_some() {
                return Err("Property definitions are ambiguous. Reload the definitions.");
            }
        }
        let mut seen = BTreeSet::new();
        let mut ordered = vec![];
        for (index, a) in definition.assignments.iter().enumerate() {
            if !seen.insert(&a.property_code) {
                return Err("A property assignment is duplicated.");
            }
            let p = by_code
                .get(a.property_code.as_str())
                .ok_or("A required property definition is unavailable.")?;
            metadata::object(&p.native_metadata)?;
            if matches!(p.multivalued, Presence::Present(value) if value != a.multivalued) {
                return Err("The property's multiplicity disagrees with its assignment.");
            }
            let am = metadata::object(&a.native_metadata)?;
            let behavior = match am.get("behavior") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::Object(b)) => Some(
                    b.get("kind")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("The field behavior is invalid.")?,
                ),
                _ => return Err("The field behavior is invalid."),
            };
            let generated = behavior == Some("DYNAMIC_PROPERTY");
            let managed = behavior == Some("MANAGED_PROPERTY");
            // Unknown attached behavior must not be bypassed by an editable flag.
            let editable = a.editable && a.visible && behavior.is_none();
            let (scalar_kind, array) = values::datatype(&p.datatype, a.multivalued)?;
            let vocabulary = nullable(&p.vocabulary_code);
            let reference_type = nullable(&p.reference_type_code);
            if scalar_kind == "vocabulary" && vocabulary.as_ref().is_none_or(|v| v.is_empty()) {
                return Err("The controlled vocabulary is missing.");
            }
            let order = match &a.ordinal {
                Presence::Missing => None,
                Presence::Present(n) => {
                    if n.0.is_empty() || !n.0.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("The field order is invalid.");
                    }
                    Some(n.0.trim_start_matches('0').to_owned())
                }
            };
            ordered.push((
                order,
                index,
                Field {
                    code: p.code.clone(),
                    label: a.label.clone(),
                    help: optional(&a.description)
                        .or_else(|| optional(&p.description))
                        .unwrap_or_default(),
                    section: optional(&a.section),
                    unit: nullable(&p.unit),
                    vocabulary,
                    reference_type,
                    datatype: p.datatype.clone(),
                    multivalued: a.multivalued,
                    required: a.required,
                    source_required: a.required,
                    process_required: false,
                    editable,
                    visible: a.visible,
                    generated,
                    managed,
                    scalar_kind,
                    array,
                },
            ));
        }
        // Decimal string ordering avoids overflow and the lexical 10-before-2 bug.
        ordered.sort_by(|(a, ai, _), (b, bi, _)| match (a, b) {
            (Some(a), Some(b)) => a
                .len()
                .cmp(&b.len())
                .then_with(|| a.cmp(b))
                .then(ai.cmp(bi)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => ai.cmp(bi),
        });
        use dto::{EntityKind as K, PlacementKind as P};
        let placements = match definition.kind {
            K::Spaces => vec![],
            K::Projects => vec![P::Space],
            K::Collections => vec![P::Project],
            K::Objects => vec![P::Shared, P::Space, P::Project, P::Collection],
            K::Datasets => vec![P::Object, P::Collection],
        };
        let mut model = Self {
            kind: definition.kind.clone(),
            type_code: definition.code.clone(),
            type_revision: definition.revision.clone(),
            label: definition.label.clone(),
            fields: ordered.into_iter().map(|(_, _, f)| f).collect(),
            generated_code,
            code_prefix,
            placements,
            process_context: None,
        };
        if let Some(g) = guidance {
            guidance::apply(&mut model, g)?;
        }
        Ok(model)
    }
}
