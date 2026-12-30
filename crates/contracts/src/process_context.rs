//! Selection of an exact published workflow snapshot. This is shared structural
//! validation; callers must separately authorize the process and native record.
use crate::{dto, values::Nullable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionError {
    Unavailable,
    Invalid,
}
impl SelectionError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "process_context_unavailable",
            Self::Invalid => "invalid_process_context",
        }
    }
}

pub fn select<'a>(
    process: &'a dto::ProcessDefinition,
    context: &dto::ProcessSubmissionContext,
    kind: dto::EntityKind,
    type_code: &str,
) -> Result<&'a dto::ProcessStep, SelectionError> {
    if process.state != dto::ProcessDefinitionState::Published
        || process.id != context.process_id
        || process.revision != context.process_revision
        || process.published_revision != Nullable::Value(context.process_revision.0.clone())
    {
        return Err(SelectionError::Unavailable);
    }
    let mut nodes = process.steps.iter().filter(|n| n.id == context.node_id);
    let node = nodes.next().ok_or(SelectionError::Unavailable)?;
    if nodes.next().is_some() {
        return Err(SelectionError::Unavailable);
    }
    let native_kind = match kind {
        dto::EntityKind::Objects => dto::ProcessTypeRefKind::Objects,
        dto::EntityKind::Collections => dto::ProcessTypeRefKind::Collections,
        dto::EntityKind::Datasets => dto::ProcessTypeRefKind::Datasets,
        _ => return Err(SelectionError::Invalid),
    };
    let bindings = match context.binding_role {
        dto::ProcessSubmissionContextBindingRole::Input => &node.inputs,
        dto::ProcessSubmissionContextBindingRole::Output => &node.outputs,
    };
    if !process.proposal_ids.is_empty()
        || !process
            .schema_release_ids
            .contains(&context.binding.schema_release_id)
        || bindings.iter().filter(|b| **b == context.binding).count() != 1
        || context.binding.kind != native_kind
        || context.binding.type_code != type_code
        || !matches!(
            process.workspace.kind,
            dto::EntityKind::Spaces | dto::EntityKind::Projects
        )
    {
        return Err(SelectionError::Invalid);
    }
    Ok(node)
}
