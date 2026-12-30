//! Pure impact assessment over a version-pinned native projection and a complete
//! observation supplied by the adapter. Source approval and commit authorization
//! remain separate server/coordinator gates. No raw bundle becomes an authority.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefinitionKind {
    Object,
    Collection,
    Dataset,
    Property,
    Assignment,
    Vocabulary,
    Term,
    Behavior,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefinitionKey {
    pub kind: DefinitionKind,
    pub code: String,
    /// Assignments use a kind-qualified type; terms use their vocabulary code.
    pub owner: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constraints {
    pub datatype: Option<String>,
    pub multiple: Option<bool>,
    pub reference_target: Option<String>,
    pub vocabulary: Option<String>,
    pub required: bool,
    pub behavior_digest: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetDefinition {
    pub key: DefinitionKey,
    /// Canonical native semantic fields, produced by the versioned adapter.
    /// Provenance/annotations that live only in the catalog are not SQL fields.
    pub native: Value,
    pub constraints: Constraints,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub key: DefinitionKey,
    pub current: Option<TargetDefinition>,
    pub records: u64,
    /// Records actually carrying values for this definition. An optional field
    /// absent from an existing record does not make that value incompatible.
    pub values_present: u64,
    pub missing_required: u64,
    pub invalid_values: u64,
    pub dependent_references: u64,
    /// True only after all relevant native validation predicates were checked.
    pub validation_complete: bool,
    pub blockers: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeState {
    pub revision: String,
    pub observations: Vec<Observation>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Addition,
    Equivalent,
    Update,
    Removal,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub key: DefinitionKey,
    pub kind: ChangeKind,
    pub before: Option<TargetDefinition>,
    pub after: Option<TargetDefinition>,
    pub affected_records: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockerCode {
    MissingRequiredValues,
    IncompatibleValues,
    ReferencedRemoval,
    IncompleteValidation,
    UnsupportedSemantics,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocker {
    pub key: DefinitionKey,
    pub code: BlockerCode,
    pub message: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub native_revision: String,
    pub changes: Vec<Change>,
    pub blockers: Vec<Blocker>,
}
impl Assessment {
    pub fn can_apply(&self) -> bool {
        self.blockers.is_empty()
    }
    pub fn no_op(&self) -> bool {
        self.changes
            .iter()
            .all(|c| c.kind == ChangeKind::Equivalent)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewError {
    Stale,
    Invalid,
    Budget,
    IncompleteObservation,
}
fn text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(|c| c.is_control())
}
fn valid_key(key: &DefinitionKey) -> bool {
    text(&key.code, 512)
        && key.owner.as_ref().is_none_or(|o| text(o, 1024))
        && key.owner.is_some()
            == matches!(key.kind, DefinitionKind::Assignment | DefinitionKind::Term)
}
fn definition(value: &TargetDefinition) -> Result<usize, PreviewError> {
    if !valid_key(&value.key)
        || !value.native.is_object()
        || [
            &value.constraints.datatype,
            &value.constraints.reference_target,
            &value.constraints.vocabulary,
            &value.constraints.behavior_digest,
        ]
        .into_iter()
        .flatten()
        .any(|s| !text(s, 1024))
    {
        return Err(PreviewError::Invalid);
    }
    let bytes = serde_json::to_vec(value)
        .map_err(|_| PreviewError::Invalid)?
        .len();
    if bytes > 1024 * 1024 {
        return Err(PreviewError::Budget);
    }
    Ok(bytes)
}
/// `managed` is the exact previously activated source scope, obtained from the
/// control store. Omitted unrelated native definitions never become deletions.
pub fn assess(
    expected_revision: &str,
    desired: &[TargetDefinition],
    managed: &[DefinitionKey],
    state: &NativeState,
) -> Result<Assessment, PreviewError> {
    if !text(expected_revision, 512) || !text(&state.revision, 512) {
        return Err(PreviewError::Invalid);
    }
    if expected_revision != state.revision {
        return Err(PreviewError::Stale);
    }
    if desired.len() > 65_536 || managed.len() > 65_536 || state.observations.len() > 65_536 {
        return Err(PreviewError::Budget);
    }
    let mut bytes = 0;
    let mut wanted = BTreeMap::new();
    for value in desired {
        bytes += definition(value)?;
        if wanted.insert(&value.key, value).is_some() {
            return Err(PreviewError::Invalid);
        }
    }
    let mut scope: BTreeSet<_> = wanted.keys().copied().collect();
    let mut previous = BTreeSet::new();
    for key in managed {
        if !valid_key(key) || !previous.insert(key) {
            return Err(PreviewError::Invalid);
        }
        scope.insert(key);
    }
    let mut observed = BTreeMap::new();
    for value in &state.observations {
        if !valid_key(&value.key)
            || value.values_present > value.records
            || value.missing_required > value.records
            || value.invalid_values > value.records
            || value.blockers.len() > 256
            || value.blockers.iter().any(|b| !text(b, 4096))
            || observed.insert(&value.key, value).is_some()
        {
            return Err(PreviewError::Invalid);
        }
        if let Some(current) = &value.current {
            if current.key != value.key {
                return Err(PreviewError::Invalid);
            }
            bytes += definition(current)?;
        }
    }
    if bytes > 128 * 1024 * 1024 {
        return Err(PreviewError::Budget);
    }
    if observed.keys().copied().collect::<BTreeSet<_>>() != scope {
        return Err(PreviewError::IncompleteObservation);
    }
    let mut result = Assessment {
        native_revision: state.revision.clone(),
        changes: vec![],
        blockers: vec![],
    };
    for key in scope {
        let observation = observed[key];
        let before = observation.current.as_ref();
        let after = wanted.get(key).copied();
        let kind = match (before, after) {
            (Some(a), Some(b)) if a == b => ChangeKind::Equivalent,
            (None, None) => ChangeKind::Equivalent,
            (None, Some(_)) => ChangeKind::Addition,
            (Some(_), None) => ChangeKind::Removal,
            _ => ChangeKind::Update,
        };
        let mut block = |code, message: String| {
            result.blockers.push(Blocker {
                key: key.clone(),
                code,
                message,
            })
        };
        for reason in &observation.blockers {
            block(BlockerCode::UnsupportedSemantics, reason.clone());
        }
        if kind != ChangeKind::Equivalent {
            if !observation.validation_complete {
                block(
                    BlockerCode::IncompleteValidation,
                    "Native validation or the impact scan is incomplete.".into(),
                );
            }
            if observation.invalid_values > 0 {
                block(
                    BlockerCode::IncompatibleValues,
                    format!(
                        "{} existing records fail the proposed constraints.",
                        observation.invalid_values
                    ),
                );
            }
            if after.is_some_and(|d| d.constraints.required) && observation.missing_required > 0 {
                block(
                    BlockerCode::MissingRequiredValues,
                    format!(
                        "{} existing records have no required value.",
                        observation.missing_required
                    ),
                );
            }
            if let (Some(a), Some(b)) = (before, after) {
                let a = &a.constraints;
                let b = &b.constraints;
                if observation.values_present > 0
                    && (a.datatype != b.datatype
                        || a.multiple != b.multiple
                        || a.reference_target != b.reference_target
                        || a.vocabulary != b.vocabulary)
                {
                    block(BlockerCode::IncompatibleValues,"Existing values prevent changing their datatype, multiplicity or reference/vocabulary target.".into());
                }
            }
            if kind == ChangeKind::Removal
                && (observation.records > 0 || observation.dependent_references > 0)
            {
                block(
                    BlockerCode::ReferencedRemoval,
                    format!(
                        "Removal would affect {} existing records and {} dependent native references.",
                        observation.records, observation.dependent_references
                    ),
                );
            }
        }
        result.changes.push(Change {
            key: key.clone(),
            kind,
            before: before.cloned(),
            after: after.cloned(),
            affected_records: observation.records,
        });
    }
    Ok(result)
}
