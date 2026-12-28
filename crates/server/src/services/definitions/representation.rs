use crate::services::representation::RepresentationError;
use openmis_compatibility::openbis_7_0::definitions::Definition;
use openmis_domain::metadata::definitions::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
#[cfg(test)]
#[path = "representation_tests.rs"]
mod tests;
fn source_digest(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}
fn optional(result: &mut Value, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        result[key] = json!(value);
    }
}
fn annotations(values: &[SemanticAnnotation]) -> Vec<Value> {
    values.iter().map(|a|json!({"id":a.id,"predicate_ontology":a.predicate_ontology,"predicate_version":a.predicate_version,"predicate_accession":a.predicate_accession,"descriptor_ontology":a.descriptor_ontology,"descriptor_version":a.descriptor_version,"descriptor_accession":a.descriptor_accession})).collect()
}
fn behavior(b: &BehaviorReference) -> Value {
    json!({"id":b.id,"kind":b.kind,"entity_kind":b.entity_kind,"plugin_type":b.plugin_type,"description":b.description,"source_sha256":b.source_sha256,"revision":b.revision,"available":b.available})
}
fn assignment(a: &PropertyAssignment) -> Result<Value, RepresentationError> {
    if a.ordinal <= 0 {
        return Err(RepresentationError);
    }
    let mut result = json!({"property_code":a.definition.code,"required":a.required,"multivalued":a.definition.multivalued,"label":a.definition.label,"description":a.definition.description,"ordinal":a.ordinal.to_string(),"editable":a.editable,"visible":a.visible,"inherited_from":null});
    optional(&mut result, "section", &a.section);
    result["native_metadata"]=json!(json!({"internal":a.internal,"internal_namespace":a.internal_namespace,"show_raw_value":a.show_raw_value,"unique":a.unique,"pattern":a.pattern,"pattern_kind":a.pattern_kind,"pattern_regex":a.pattern_regex,"behavior":a.behavior.as_ref().map(behavior),"annotations":annotations(&a.annotations),"revision":a.revision}).to_string());
    Ok(result)
}
fn requirement(r: &Requirement) -> (&'static str, Option<&str>, Value) {
    match r {
        Requirement::GeneratedCode { prefix } => ("generated_code", None, json!({"prefix":prefix})),
        Requirement::InheritedValues => ("inherited_values", None, json!({})),
        Requirement::InternalType => ("internal_type", None, json!({})),
        Requirement::UniqueProperty { code } => {
            ("unique_property", Some(code), json!({"property_code":code}))
        }
        Requirement::ObjectReference { code, target_type } => (
            "object_reference",
            Some(code),
            json!({"property_code":code,"target_type":target_type}),
        ),
        Requirement::ValidationScript(b) => ("validation_script", None, behavior(b)),
        Requirement::AssignmentScript { code, behavior: b } => (
            "assignment_script",
            Some(code),
            json!({"property_code":code,"behavior":behavior(b)}),
        ),
        Requirement::PropertySchema { code, schema } => (
            "property_schema",
            Some(code),
            json!({"property_code":code,"schema":schema}),
        ),
        Requirement::Transformation { code, source } => (
            "transformation",
            Some(code),
            json!({"property_code":code,"source_sha256":source_digest(source)}),
        ),
        Requirement::Pattern {
            code,
            pattern,
            kind,
            regex,
        } => (
            "pattern",
            Some(code),
            json!({"property_code":code,"pattern":pattern,"kind":kind,"regex":regex}),
        ),
    }
}
fn entity_type(t: &EntityType, show_internal: bool) -> Result<Value, RepresentationError> {
    let assignments = t
        .assignments
        .iter()
        .filter(|a| show_internal || !a.definition.internal)
        .collect::<Vec<_>>();
    let hidden = assignments.len() != t.assignments.len();
    let mut names = std::collections::BTreeSet::new();
    let mut requirements = Vec::new();
    for r in &t.requirements {
        let (name, property, detail) = requirement(r);
        if property.is_some_and(|code| !assignments.iter().any(|a| a.definition.code == code)) {
            continue;
        }
        names.insert(name);
        requirements.push(json!({"kind":name,"detail":detail}));
    }
    if hidden {
        names.insert("restricted_assignments");
    }
    let kind = match t.kind {
        EntityKind::Collection => "collections",
        EntityKind::Object => "objects",
        EntityKind::Dataset => "datasets",
    };
    let mut value = json!({"kind":kind,"code":t.code,"revision":t.revision,"label":t.code,"ancestry":t.ancestry,"assignments":assignments.into_iter().map(assignment).collect::<Result<Vec<_>,_>>()?,"required_behaviors":names});
    optional(&mut value, "description", &t.description);
    optional(&mut value, "metadata", &t.metadata);
    let object=t.object_options.as_ref().map(|o|json!({"listable":o.listable,"generated_from_depth":o.generated_from_depth,"part_of_depth":o.part_of_depth,"auto_generated_code":o.auto_generated_code,"generated_code_prefix":o.generated_code_prefix,"subcode_unique":o.subcode_unique,"inherit_properties":o.inherit_properties,"show_parent_metadata":o.show_parent_metadata}));
    let dataset=t.dataset_options.as_ref().map(|o|json!({"main_path":o.main_path,"main_pattern":o.main_pattern,"deletion_disallow":o.deletion_disallow}));
    let groups = t
        .groups
        .iter()
        .filter(|g| show_internal || !g.internal)
        .map(|g| json!({"code":g.code,"internal":g.internal,"metadata":g.metadata}))
        .collect::<Vec<_>>();
    value["native_metadata"]=json!(json!({"internal":t.internal,"object_options":object,"dataset_options":dataset,"groups":groups,"annotations":annotations(&t.annotations),"requirements":requirements,"restricted_assignments":hidden}).to_string());
    Ok(value)
}
pub(super) fn definition(
    item: &Definition,
    show_internal: bool,
) -> Result<Value, RepresentationError> {
    Ok(match item {
        Definition::Type(r) => return entity_type(&r.entity, show_internal),
        Definition::Property(r) => {
            let p = &r.entity;
            let mut value = json!({"code":p.code,"revision":p.revision,"label":p.label,"datatype":p.datatype,"description":p.description,"multivalued":p.multivalued,"unit":p.unit,"vocabulary_code":p.vocabulary_code,"reference_type_code":p.reference_type_code});
            optional(&mut value, "metadata", &p.metadata);
            value["native_metadata"]=json!(json!({"internal":p.internal,"schema":p.schema,"transformation_sha256":p.transformation.as_deref().map(source_digest),"annotations":annotations(&p.annotations)}).to_string());
            value
        }
        Definition::Vocabulary(r) => {
            let v = &r.entity;
            let mut value = json!({"code":v.code,"revision":v.revision,"label":v.code});
            optional(&mut value, "description", &v.description);
            value["native_metadata"]=json!(json!({"internal":v.internal,"chosen_from_list":v.chosen_from_list,"source_uri":v.source_uri}).to_string());
            value
        }
        Definition::Term(r) => {
            let t = &r.entity;
            if t.ordinal <= 0 {
                return Err(RepresentationError);
            }
            let mut value = json!({"code":t.code,"vocabulary_code":t.vocabulary_code,"label":t.label.as_ref().unwrap_or(&t.code),"ordinal":t.ordinal.to_string(),"official":t.official});
            optional(&mut value, "description", &t.description);
            value["native_metadata"] = json!(
                json!({"internal":t.internal,"native_label":t.label,"revision":t.revision})
                    .to_string()
            );
            value
        }
    })
}
