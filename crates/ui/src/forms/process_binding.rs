//! Explicit published workflow selection. A selection carries an immutable
//! revision and never changes automatically when the workflow head advances.
use openmis_contracts::{dto, values::Nullable};
pub fn choices(
    process: &dto::ProcessDefinition,
    kind: &dto::EntityKind,
    type_code: Option<&str>,
) -> Vec<(String, dto::ProcessSubmissionContext)> {
    if process.state != dto::ProcessDefinitionState::Published
        || process.published_revision != Nullable::Value(process.revision.0.clone())
        || !process.proposal_ids.is_empty()
    {
        return vec![];
    }
    let target = match kind {
        dto::EntityKind::Objects => dto::ProcessTypeRefKind::Objects,
        dto::EntityKind::Collections => dto::ProcessTypeRefKind::Collections,
        dto::EntityKind::Datasets => dto::ProcessTypeRefKind::Datasets,
        _ => return vec![],
    };
    let mut choices = vec![];
    for node in &process.steps {
        for (role, label, bindings) in [
            (
                dto::ProcessSubmissionContextBindingRole::Input,
                "Input",
                &node.inputs,
            ),
            (
                dto::ProcessSubmissionContextBindingRole::Output,
                "Output",
                &node.outputs,
            ),
        ] {
            for binding in bindings {
                if binding.kind == target && type_code.is_none_or(|t| t == binding.type_code) {
                    let context = dto::ProcessSubmissionContext {
                        process_id: process.id.clone(),
                        process_revision: process.revision.clone(),
                        node_id: node.id.clone(),
                        binding_role: role.clone(),
                        binding: binding.clone(),
                    };
                    if openmis_contracts::process_context::select(
                        process,
                        &context,
                        kind.clone(),
                        &binding.type_code,
                    )
                    .is_ok()
                    {
                        choices.push((
                            format!("{} · {label} · {}", node.title, binding.type_code),
                            context,
                        ));
                    }
                }
            }
        }
    }
    choices
}
#[cfg(target_arch = "wasm32")]
mod picker;
#[cfg(target_arch = "wasm32")]
pub use picker::ProcessBinding;
