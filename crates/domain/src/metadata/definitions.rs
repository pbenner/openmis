#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Object,
    Collection,
    Dataset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticAnnotation {
    pub id: String,
    pub predicate_ontology: Option<String>,
    pub predicate_version: Option<String>,
    pub predicate_accession: Option<String>,
    pub descriptor_ontology: Option<String>,
    pub descriptor_version: Option<String>,
    pub descriptor_accession: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorReference {
    pub id: String,
    pub technical_id: i64,
    pub kind: String,
    pub entity_kind: Option<String>,
    pub plugin_type: String,
    pub description: Option<String>,
    pub source: String,
    pub source_sha256: String,
    pub revision: String,
    pub available: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requirement {
    GeneratedCode {
        prefix: String,
    },
    InheritedValues,
    InternalType,
    UniqueProperty {
        code: String,
    },
    ObjectReference {
        code: String,
        target_type: Option<String>,
    },
    ValidationScript(BehaviorReference),
    AssignmentScript {
        code: String,
        behavior: BehaviorReference,
    },
    PropertySchema {
        code: String,
        schema: String,
    },
    Transformation {
        code: String,
        source: String,
    },
    Pattern {
        code: String,
        pattern: Option<String>,
        kind: Option<String>,
        regex: Option<String>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyDefinition {
    pub code: String,
    pub label: String,
    pub description: String,
    pub datatype: String,
    pub multivalued: bool,
    pub internal: bool,
    pub vocabulary_code: Option<String>,
    pub reference_type_code: Option<String>,
    /// Schema 213 has no native unit column; provider-specific metadata remains
    /// intact for its explicit importer to interpret.
    pub unit: Option<String>,
    pub metadata: Option<String>,
    pub schema: Option<String>,
    pub transformation: Option<String>,
    pub revision: String,
    pub annotations: Vec<SemanticAnnotation>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyAssignment {
    pub id: i64,
    pub definition: PropertyDefinition,
    pub required: bool,
    pub internal: bool,
    pub internal_namespace: bool,
    pub visible: bool,
    pub editable: bool,
    pub show_raw_value: bool,
    pub unique: bool,
    pub ordinal: i64,
    pub section: Option<String>,
    pub pattern: Option<String>,
    pub pattern_kind: Option<String>,
    pub pattern_regex: Option<String>,
    pub behavior: Option<BehaviorReference>,
    pub annotations: Vec<SemanticAnnotation>,
    pub revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectTypeOptions {
    pub listable: bool,
    pub generated_from_depth: i32,
    pub part_of_depth: i32,
    pub auto_generated_code: bool,
    pub generated_code_prefix: String,
    pub subcode_unique: bool,
    pub inherit_properties: bool,
    pub show_parent_metadata: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetTypeOptions {
    pub main_path: Option<String>,
    pub main_pattern: Option<String>,
    pub deletion_disallow: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeGroup {
    pub code: String,
    pub internal: bool,
    pub metadata: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityType {
    pub kind: EntityKind,
    pub code: String,
    pub description: Option<String>,
    pub internal: bool,
    pub metadata: Option<String>,
    pub revision: String,
    /// Native type groups are tags, not an inheritance hierarchy. Provider
    /// ancestry is supplied by approved catalog definitions; never infer it from
    /// inherit_properties (which describes object-value behavior).
    pub ancestry: Vec<String>,
    pub groups: Vec<TypeGroup>,
    pub object_options: Option<ObjectTypeOptions>,
    pub dataset_options: Option<DatasetTypeOptions>,
    pub assignments: Vec<PropertyAssignment>,
    pub requirements: Vec<Requirement>,
    pub annotations: Vec<SemanticAnnotation>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vocabulary {
    pub code: String,
    pub description: Option<String>,
    pub internal: bool,
    pub chosen_from_list: bool,
    pub source_uri: Option<String>,
    pub revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularyTerm {
    pub code: String,
    pub vocabulary_code: String,
    pub label: Option<String>,
    pub description: Option<String>,
    pub ordinal: i64,
    pub official: bool,
    pub internal: bool,
    pub revision: String,
}
