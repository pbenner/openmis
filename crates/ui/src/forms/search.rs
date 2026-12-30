//! Search operands reuse the record editor's exact scalar and ordered-array parser.
use super::{
    metadata,
    model::{Field, Input},
    values,
};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
impl Field {
    pub fn search(definition: &dto::PropertyDefinition) -> Result<Self, &'static str> {
        let (scalar_kind, array) = values::datatype(
            &definition.datatype,
            matches!(definition.multivalued, Presence::Present(true)),
        )?;
        let text = |v: &Presence<Nullable<String>>| match v {
            Presence::Present(Nullable::Value(v)) => Some(v.clone()),
            _ => None,
        };
        let metadata = metadata::object(&definition.native_metadata)?;
        let vocabulary = text(&definition.vocabulary_code);
        if scalar_kind == "vocabulary" && vocabulary.as_ref().is_none_or(|v| v.is_empty()) {
            return Err("The property's vocabulary is unavailable.");
        }
        Ok(Self {
            code: definition.code.clone(),
            label: match &definition.label {
                Presence::Present(v) => v.clone(),
                _ => definition.code.clone(),
            },
            help: match &definition.description {
                Presence::Present(v) => v.clone(),
                Presence::Missing => String::new(),
            },
            section: None,
            unit: metadata::text(metadata.get("unit"))?,
            vocabulary,
            reference_type: text(&definition.reference_type_code),
            datatype: definition.datatype.clone(),
            multivalued: array,
            required: true,
            source_required: false,
            process_required: false,
            editable: true,
            visible: true,
            generated: false,
            managed: false,
            scalar_kind,
            array,
        })
    }
    pub fn search_value(&self, input: &Input) -> Result<dto::PropertyValue, &'static str> {
        match values::parse(self, input)? {
            Presence::Present(Nullable::Value(v)) => Ok(v),
            _ => Err(
                "Enter a filter value, or choose an operator that tests whether the field is set.",
            ),
        }
    }
    pub fn search_operators(&self) -> &'static [(&'static str, &'static str)] {
        if self.array
            || matches!(
                self.scalar_kind,
                "boolean" | "vocabulary" | "object" | "json" | "xml"
            )
        {
            &[
                ("eq", "Equals"),
                ("ne", "Does not equal"),
                ("is_set", "Is set"),
                ("is_null", "Is unset"),
            ]
        } else if matches!(self.scalar_kind, "integer" | "real" | "date" | "timestamp") {
            &[
                ("eq", "Equals"),
                ("ne", "Does not equal"),
                ("lt", "Less than"),
                ("lte", "At most"),
                ("gt", "Greater than"),
                ("gte", "At least"),
                ("is_set", "Is set"),
                ("is_null", "Is unset"),
            ]
        } else {
            &[
                ("eq", "Equals"),
                ("ne", "Does not equal"),
                ("contains", "Contains text"),
                ("starts_with", "Starts with"),
                ("is_set", "Is set"),
                ("is_null", "Is unset"),
            ]
        }
    }
}
