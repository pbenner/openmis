use super::*;
use crate::openbis_7_0::{
    bam_behaviors,
    definitions::{self, Definition, DefinitionQuery},
    records::RecordKind,
};
use openmis_domain::metadata::{
    definitions as native,
    preview::{Constraints, DefinitionKind},
};
use serde_json::{Value, json};

pub(super) struct Cell {
    pub current: Option<TargetDefinition>,
    pub id: Option<i64>,
    pub parent_id: Option<i64>,
    pub protected: bool,
    pub unverified: bool,
}
impl Cell {
    fn absent() -> Self {
        Self {
            current: None,
            id: None,
            parent_id: None,
            protected: false,
            unverified: false,
        }
    }
}
pub(super) fn type_kind(key: &DefinitionKey) -> Result<(RecordKind, String), ReadError> {
    match key.kind {
        DefinitionKind::Object => Ok((RecordKind::Objects, key.code.clone())),
        DefinitionKind::Collection => Ok((RecordKind::Collections, key.code.clone())),
        DefinitionKind::Dataset => Ok((RecordKind::Datasets, key.code.clone())),
        DefinitionKind::Assignment => {
            let (kind, code) = key
                .owner
                .as_deref()
                .and_then(|o| o.split_once(':'))
                .ok_or(ReadError::Invalid)?;
            let kind = match kind {
                "object" => RecordKind::Objects,
                "collection" => RecordKind::Collections,
                "dataset" => RecordKind::Datasets,
                _ => return Err(ReadError::Invalid),
            };
            Ok((kind, code.into()))
        }
        _ => Err(ReadError::Invalid),
    }
}
fn property_constraints(p: &native::PropertyDefinition) -> Constraints {
    Constraints {
        datatype: Some(p.datatype.clone()),
        multiple: Some(p.multivalued),
        reference_target: p.reference_type_code.clone(),
        vocabulary: p.vocabulary_code.clone(),
        ..Constraints::default()
    }
}
fn assignment(key: &DefinitionKey, a: &native::PropertyAssignment, parent: i64) -> Cell {
    let behavior = a.behavior.as_ref();
    Cell {
        current: Some(TargetDefinition {
            key: key.clone(),
            native: json!({"required":a.required,"visible_in_edit":a.editable,"section":a.section,"ordinal":a.ordinal,"unique":a.unique,"internal":a.internal,"dynamic_behavior":behavior.map(|b|&b.id),"show_raw_value":a.show_raw_value}),
            constraints: Constraints {
                required: a.required,
                behavior_digest: behavior.map(|b| b.source_sha256.clone()),
                ..property_constraints(&a.definition)
            },
        }),
        id: Some(a.id),
        parent_id: Some(parent),
        protected: a.internal || a.internal_namespace || a.definition.internal,
        unverified: behavior.is_some()
            || a.pattern.is_some()
            || a.pattern_kind.is_some()
            || a.pattern_regex.is_some()
            || a.definition.schema.is_some()
            || a.definition.transformation.is_some(),
    }
}
fn type_cell(key: &DefinitionKey, t: &native::EntityType, id: i64) -> Cell {
    let behavior = t.requirements.iter().find_map(|r| {
        if let native::Requirement::ValidationScript(b) = r {
            Some(b)
        } else {
            None
        }
    });
    let mut fields =
        json!({"description":t.description,"validation_behavior":behavior.map(|b|&b.id)});
    if let Some(options) = &t.object_options {
        fields["auto_generate"] = options.auto_generated_code.into();
        fields["prefix"] = options.generated_code_prefix.clone().into();
    }
    if let Some(options) = &t.dataset_options {
        fields["main_path"] = json!(options.main_path);
        fields["main_pattern"] = json!(options.main_pattern);
    }
    let unverified = t.requirements.iter().any(|r| match r {
        native::Requirement::GeneratedCode { .. }
        | native::Requirement::UniqueProperty { .. }
        | native::Requirement::ObjectReference { .. }
        | native::Requirement::InternalType => false,
        native::Requirement::ValidationScript(_) => !bam_behaviors::supports_requirement(t, r),
        _ => true,
    });
    Cell {
        current: Some(TargetDefinition {
            key: key.clone(),
            native: fields,
            constraints: Constraints {
                behavior_digest: behavior.map(|b| b.source_sha256.clone()),
                ..Constraints::default()
            },
        }),
        id: Some(id),
        parent_id: None,
        protected: t.internal,
        unverified,
    }
}
pub(super) async fn load(
    connection: &mut PgConnection,
    keys: &BTreeSet<&DefinitionKey>,
    max_bytes: usize,
) -> Result<BTreeMap<DefinitionKey, Cell>, ReadError> {
    let mut result = BTreeMap::new();
    let mut protected_vocabularies = BTreeSet::new();
    let vocabulary_codes: BTreeSet<_> = keys
        .iter()
        .filter(|k| k.kind == DefinitionKind::Term)
        .filter_map(|k| k.owner.as_ref())
        .collect();
    for code in vocabulary_codes {
        if let Some(Definition::Vocabulary(v)) =
            definitions::lookup_in(connection, &DefinitionQuery::Vocabularies, code, max_bytes)
                .await?
            && v.entity.internal
        {
            protected_vocabularies.insert(code.clone());
        }
    }
    let mut owners: BTreeMap<String, Vec<&DefinitionKey>> = BTreeMap::new();
    for key in keys {
        if matches!(
            key.kind,
            DefinitionKind::Object
                | DefinitionKind::Collection
                | DefinitionKind::Dataset
                | DefinitionKind::Assignment
        ) {
            let (kind, code) = type_kind(key)?;
            owners
                .entry(format!("{}:{code}", kind.name()))
                .or_default()
                .push(key);
        }
    }
    for group in owners.values() {
        let (kind, code) = type_kind(group[0])?;
        let found =
            definitions::lookup_in(connection, &DefinitionQuery::Types(kind), &code, max_bytes)
                .await?;
        let record = match found {
            Some(Definition::Type(t)) => Some(t),
            None => None,
            _ => return Err(ReadError::Unavailable),
        };
        for key in group {
            let mut cell = match (&record, key.kind) {
                (Some(t), DefinitionKind::Assignment) => t
                    .entity
                    .assignments
                    .iter()
                    .find(|a| a.definition.code == key.code)
                    .map(|a| assignment(key, a, t.technical_id))
                    .unwrap_or(Cell {
                        parent_id: Some(t.technical_id),
                        ..Cell::absent()
                    }),
                (Some(t), _) => type_cell(key, &t.entity, t.technical_id),
                _ => Cell::absent(),
            };
            if record.as_ref().is_some_and(|t| t.entity.internal) {
                cell.protected = true;
            }
            result.insert((*key).clone(), cell);
        }
    }
    for key in keys {
        if result.contains_key(*key) {
            continue;
        }
        let mut cell = if key.kind == DefinitionKind::Behavior {
            let rule = definitions::behavior_named_in(connection, &key.code)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            match rule {
                None => Cell::absent(),
                Some(b) => {
                    let kind = match b.kind.as_str() {
                        "ENTITY_VALIDATION" => "entity_validation",
                        "DYNAMIC_PROPERTY" => "property_dynamic",
                        other => other,
                    };
                    let target = TargetDefinition {
                        key: (*key).clone(),
                        native: json!({"name":b.id,"kind":kind,"source_sha256":b.source_sha256,"available":b.available}),
                        constraints: Constraints {
                            behavior_digest: Some(b.source_sha256.clone()),
                            ..Constraints::default()
                        },
                    };
                    Cell {
                        current: Some(target),
                        id: Some(b.technical_id),
                        parent_id: None,
                        protected: true,
                        unverified: !bam_behaviors::supports_rule(&b),
                    }
                }
            }
        } else {
            let query = match key.kind {
                DefinitionKind::Property => DefinitionQuery::Properties,
                DefinitionKind::Vocabulary => DefinitionQuery::Vocabularies,
                DefinitionKind::Term => {
                    DefinitionQuery::Terms(key.owner.clone().ok_or(ReadError::Invalid)?)
                }
                _ => return Err(ReadError::Invalid),
            };
            match definitions::lookup_in(connection, &query, &key.code, max_bytes).await? {
                None => Cell::absent(),
                Some(Definition::Property(p)) => {
                    let metadata: Value = p
                        .entity
                        .metadata
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()
                        .map_err(|_| ReadError::Unavailable)?
                        .unwrap_or_else(|| json!({}));
                    let v = &p.entity;
                    let unverified =
                        v.schema.is_some() || v.transformation.is_some() || !metadata.is_object();
                    Cell {
                        current: Some(TargetDefinition {
                            key: (*key).clone(),
                            native: json!({"label":v.label,"description":v.description,"data_type":v.datatype,"multiple":v.multivalued,"reference_target":v.reference_type_code,"vocabulary":v.vocabulary_code,"metadata":metadata}),
                            constraints: property_constraints(v),
                        }),
                        id: Some(p.technical_id),
                        parent_id: None,
                        protected: v.internal,
                        unverified,
                    }
                }
                Some(Definition::Vocabulary(v)) => Cell {
                    current: Some(TargetDefinition {
                        key: (*key).clone(),
                        native: json!({"description":v.entity.description,"url_template":v.entity.source_uri}),
                        constraints: Constraints::default(),
                    }),
                    id: Some(v.technical_id),
                    parent_id: None,
                    protected: v.entity.internal,
                    unverified: false,
                },
                Some(Definition::Term(t)) => Cell {
                    current: Some(TargetDefinition {
                        key: (*key).clone(),
                        native: json!({"label":t.entity.label,"description":t.entity.description,"official":t.entity.official,"ordinal":t.entity.ordinal}),
                        constraints: Constraints::default(),
                    }),
                    id: Some(t.technical_id),
                    parent_id: None,
                    protected: t.entity.internal,
                    unverified: false,
                },
                _ => return Err(ReadError::Unavailable),
            }
        };
        if key.kind == DefinitionKind::Term
            && key
                .owner
                .as_ref()
                .is_some_and(|o| protected_vocabularies.contains(o))
        {
            cell.protected = true;
        }
        result.insert((*key).clone(), cell);
    }
    let mut bytes = 0;
    for cell in result.values() {
        bytes += serde_json::to_vec(&cell.current)
            .map_err(|_| ReadError::Unavailable)?
            .len();
        if bytes > max_bytes {
            return Err(ReadError::Capacity);
        }
    }
    Ok(result)
}
