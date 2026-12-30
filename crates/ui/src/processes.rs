//! Presentation helpers for process composition. The server owns validation,
//! workspace permissions and publication of immutable revisions.
use openmis_contracts::{dto, values::Nullable};
use std::collections::BTreeSet;
mod bindings;
pub use bindings::{Metadata, PropertyRow, TypeChoice};

pub fn link(id: &str, revision: Option<&str>) -> String {
    let encode = |s: &str| {
        percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
    };
    let path = format!("/processes/{}", encode(id));
    match revision {
        Some(rev) => format!("{path}/revisions/{}", encode(rev)),
        None => path,
    }
}
pub fn empty() -> dto::ProcessDraftRequest {
    dto::ProcessDraftRequest {
        name: String::new(),
        purpose: String::new(),
        workspace: dto::EntityRef {
            kind: dto::EntityKind::Spaces,
            id: dto::Id(String::new()),
        },
        schema_release_ids: vec![],
        proposal_ids: vec![],
        steps: vec![],
    }
}
pub fn draft(record: &dto::ProcessDefinition) -> dto::ProcessDraftRequest {
    dto::ProcessDraftRequest {
        name: record.name.clone(),
        purpose: record.purpose.clone(),
        workspace: record.workspace.clone(),
        schema_release_ids: record.schema_release_ids.clone(),
        proposal_ids: record.proposal_ids.clone(),
        steps: record.steps.clone(),
    }
}
pub fn node(id: String) -> dto::ProcessStep {
    dto::ProcessStep {
        id: dto::Id(id),
        title: "New node".into(),
        instructions: String::new(),
        responsible_roles: vec![],
        inputs: vec![],
        outputs: vec![],
        required_properties: vec![],
        depends_on: vec![],
    }
}
/// A predecessor must not depend (directly or transitively) on this node.
pub fn can_depend(steps: &[dto::ProcessStep], node: &str, predecessor: &str) -> bool {
    let mut visited = BTreeSet::new();
    let mut pending = vec![predecessor];
    while let Some(id) = pending.pop() {
        if id == node {
            return false;
        }
        if visited.insert(id) {
            let Some(step) = steps.iter().find(|step| step.id.0 == id) else {
                return false;
            };
            pending.extend(step.depends_on.iter().map(|id| id.0.as_str()));
        }
    }
    true
}
pub fn remove_node(draft: &mut dto::ProcessDraftRequest, id: &str) {
    draft.steps.retain(|step| step.id.0 != id);
    for step in &mut draft.steps {
        step.depends_on.retain(|previous| previous.0 != id);
    }
}
pub fn pinned_in_use(draft: &dto::ProcessDraftRequest, id: &str) -> bool {
    draft.steps.iter().any(|step| {
        step.inputs
            .iter()
            .chain(&step.outputs)
            .chain(step.required_properties.iter().map(|p| &p.r#type))
            .any(|t| t.schema_release_id.0 == id)
    })
}
pub fn publication_ready(
    record: Option<&dto::ProcessDefinition>,
    draft: &dto::ProcessDraftRequest,
) -> bool {
    record.is_some_and(|r| {
        r.state == dto::ProcessDefinitionState::Draft
            && self::draft(r) == *draft
            && draft.proposal_ids.is_empty()
    })
}
pub fn validation_message(draft: &dto::ProcessDraftRequest) -> Option<&'static str> {
    if draft.name.trim().is_empty() {
        Some("Give this data model a name.")
    } else if draft.workspace.id.0.trim().is_empty() {
        Some("Choose an existing workspace.")
    } else if draft.schema_release_ids.is_empty() {
        Some("Pin at least one approved metadata-model release.")
    } else if draft.steps.is_empty() {
        Some("Add at least one workflow node.")
    } else if draft.steps.iter().any(|n| n.title.trim().is_empty()) {
        Some("Give every workflow node a title.")
    } else {
        None
    }
}
pub fn state_label(record: &dto::ProcessDefinition) -> &'static str {
    match record.state {
        dto::ProcessDefinitionState::Draft => "Draft",
        dto::ProcessDefinitionState::Published => "Published",
    }
}
pub fn published_revision(record: &dto::ProcessDefinition) -> Option<&str> {
    match &record.published_revision {
        Nullable::Value(revision) => Some(revision),
        Nullable::Null => None,
    }
}
