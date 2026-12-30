use super::*;
use openmis_contracts::values::Nullable;
use serde::Serialize;

pub struct Inspection {
    pub title: String,
    pub fields: Vec<(String, String)>,
    pub links: Vec<(&'static str, Focus)>,
}
impl Inspection {
    fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            fields: vec![],
            links: vec![],
        }
    }
    fn field(&mut self, label: &str, value: impl Into<String>) {
        let value = value.into();
        self.fields.push((
            label.into(),
            if value.is_empty() {
                "Empty text".into()
            } else {
                value
            },
        ));
    }
    fn source(&mut self, source: &b::SourceLocation) {
        self.field("Source file", source.path.0.clone());
        self.field("Source definition", source.symbol.clone());
        self.field("Source line", nullable(&source.line));
    }
}
fn json<T: Serialize>(value: &T) -> String {
    // Contract DTO serialization cannot fail for these fields.
    serde_json::to_string(value).expect("serializable contract field")
}
fn nullable<T: Serialize>(value: &Nullable<T>) -> String {
    match value {
        Nullable::Null => "Not set".into(),
        Nullable::Value(value) => json(value),
    }
}
impl CatalogIndex {
    pub fn inspect(&self, s: Selection) -> Option<Inspection> {
        let d = &self.release.bundle.0.definitions;
        let mut view;
        match s.category {
            Category::Types => {
                let t = d.entity_types.get(s.index)?;
                view = Inspection::new(&t.r#ref.code.0);
                view.field("Type", entity_ref(&t.r#ref));
                view.field("Description", t.description.r#default.clone());
                view.field(
                    "Declared parents",
                    t.ancestry
                        .declared_parents
                        .iter()
                        .map(entity_ref)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                view.field(
                    "Effective assignments",
                    t.ancestry.effective_assignments.len().to_string(),
                );
                view.field("Generated identifiers", nullable(&t.generated_code));
                view.field("Validation behavior", nullable(&t.validation_behavior));
                view.source(&t.source);
                view.links.push((
                    "Inspect assigned properties",
                    Focus::Assignments(t.r#ref.clone()),
                ));
            }
            Category::Properties => {
                let p = d.property_definitions.get(s.index)?;
                view = Inspection::new(&p.r#ref.code.0);
                view.field("Namespace", p.r#ref.namespace.0.clone());
                view.field("Label", p.label.r#default.clone());
                view.field("Description", p.description.r#default.clone());
                view.field("Data type", format!("{:?}", p.data_type));
                view.field(
                    "Multiplicity",
                    match p.multiplicity.mode {
                        b::MultiplicityMode::Single => "Single value",
                        b::MultiplicityMode::Multiple => "Multiple values",
                    },
                );
                view.field("Minimum items", nullable(&p.multiplicity.min_items));
                view.field("Maximum items", nullable(&p.multiplicity.max_items));
                view.field("Unique items", p.multiplicity.unique_items.to_string());
                view.field("Nullable items", p.multiplicity.item_nullable.to_string());
                view.field("Units", nullable(&p.units));
                view.field("Dynamic behavior", nullable(&p.dynamic_behavior));
                if let Nullable::Value(v) = &p.vocabulary {
                    view.field("Vocabulary", definition_ref(v));
                    view.links
                        .push(("Inspect vocabulary", Focus::Vocabulary(v.clone())));
                }
                if let Nullable::Value(r) = &p.reference_target {
                    view.field("Reference target", entity_ref(r));
                    view.links
                        .push(("Inspect reference target", Focus::Type(r.clone())));
                }
                view.source(&p.source);
            }
            Category::Assignments => {
                let a = d.property_assignments.get(s.index)?;
                view = Inspection::new(&a.property.code.0);
                view.field("Assignment", a.id.0.clone());
                view.field("Assigned to", entity_ref(&a.owner_type));
                view.field("Property", definition_ref(&a.property));
                view.field(
                    "Requirement",
                    if a.required { "Required" } else { "Optional" },
                );
                view.field(
                    "Edit form",
                    if a.visible_in_edit {
                        "Visible"
                    } else {
                        "Hidden"
                    },
                );
                view.field("Origin", format!("{:?}", a.origin));
                view.field("Declared in", entity_ref(&a.declared_in));
                view.field("Section", a.section.r#default.clone());
                view.field("Ordinal", nullable(&a.ordinal));
                view.field("Uniqueness", nullable(&a.uniqueness.native_value));
                view.field(
                    "Internal assignment",
                    nullable(&a.internal_assignment.native_value),
                );
                view.source(&a.source);
                view.links.push((
                    "Inspect property definition",
                    Focus::Property(a.property.clone()),
                ));
                view.links
                    .push(("Inspect owner type", Focus::Type(a.owner_type.clone())));
            }
            Category::Vocabularies => {
                let v = d.vocabularies.get(s.index)?;
                view = Inspection::new(&v.r#ref.code.0);
                view.field("Namespace", v.r#ref.namespace.0.clone());
                view.field("Description", v.description.r#default.clone());
                view.field("URL template", nullable(&v.url_template));
                view.source(&v.source);
                view.links
                    .push(("Inspect vocabulary terms", Focus::Terms(v.r#ref.clone())));
            }
            Category::Terms => {
                let t = d.vocabulary_terms.get(s.index)?;
                view = Inspection::new(&t.code.0);
                view.field("Vocabulary", definition_ref(&t.vocabulary));
                view.field("Label", t.label.r#default.clone());
                view.field("Description", t.description.r#default.clone());
                view.field("Official", t.official.to_string());
                view.field("Ordinal", nullable(&t.ordinal));
                view.source(&t.source);
                view.links.push((
                    "Inspect vocabulary",
                    Focus::Vocabulary(t.vocabulary.clone()),
                ));
            }
            Category::Behaviors => {
                let b = d.behavior_references.get(s.index)?;
                view = Inspection::new(&b.r#ref.code.0);
                view.field("Namespace", b.r#ref.namespace.0.clone());
                view.field("Behavior", format!("{:?}", b.kind));
                view.field("Required capability", b.required_capability.0.clone());
                view.field("Source reference", b.source_reference.clone());
                view.field("Source digest", nullable(&b.source_code_digest));
                view.source(&b.source);
            }
        }
        Some(view)
    }
}
