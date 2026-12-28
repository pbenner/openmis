use super::{Attribution, Modification, values::Properties};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Shared,
    Space(String),
    Project {
        id: String,
        space: String,
    },
    Collection {
        id: String,
        project: String,
        space: String,
    },
}

/// Native lifecycle identifiers; no invented cross-version deletion enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    pub deletion_id: Option<String>,
    pub original_deletion: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub id: String,
    pub code: String,
    pub identifier: Option<String>,
    pub placement: Placement,
    pub container: Option<String>,
    pub type_code: String,
    pub properties: Properties,
    pub metadata: Option<String>,
    pub revision: String,
    pub created: Attribution,
    pub modified: Modification,
    pub deletion: Deletion,
    pub version: Option<i32>,
    pub frozen: bool,
    pub frozen_for_components: bool,
    pub frozen_for_children: bool,
    pub frozen_for_parents: bool,
    pub frozen_for_datasets: bool,
    pub immutable_data_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub code: String,
    pub project: String,
    pub type_code: String,
    pub properties: Properties,
    pub metadata: Option<String>,
    pub revision: String,
    pub created: Attribution,
    pub modified: Modification,
    pub deletion: Deletion,
    pub version: Option<i32>,
    pub public: bool,
    pub frozen: bool,
    pub frozen_for_objects: bool,
    pub frozen_for_datasets: bool,
    pub immutable_data_at: Option<i64>,
}
