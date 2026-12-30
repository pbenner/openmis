//! Conditional lifecycle intents and truthful, typed operation outcomes.
use crate::transport::{Client, UiError, records::entity_kind};
use openmis_contracts::{dto, values::Presence};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Delete,
    Restore,
    Archive,
    Unarchive,
}
impl Action {
    pub fn operation(self) -> &'static str {
        match self {
            Self::Delete => "delete_entity",
            Self::Restore => "restore_entity",
            Self::Archive | Self::Unarchive => "change_entity_lifecycle",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Delete => "Delete record",
            Self::Restore => "Restore record",
            Self::Archive => "Request archive",
            Self::Unarchive => "Request unarchive",
        }
    }
}
fn permanent(kind: &dto::EntityKind) -> bool {
    matches!(kind, dto::EntityKind::Spaces | dto::EntityKind::Projects)
}
#[derive(Debug, Clone)]
pub struct Command {
    pub record: dto::Entity,
    pub action: Action,
}
#[derive(Debug, Clone)]
pub enum Outcome {
    Deleted(dto::DeletionResult),
    Updated {
        action: Action,
        record: Box<dto::Entity>,
    },
}
impl Outcome {
    pub fn message(&self) -> String {
        match self {
            Self::Deleted(result) if result.purged => "Record permanently deleted.".into(),
            Self::Deleted(_) => {
                "Record moved to trash. Native deletion-batch rules were applied.".into()
            }
            Self::Updated {
                action: Action::Restore,
                ..
            } => "Record restored. Native deletion-batch rules were applied.".into(),
            Self::Updated { record, .. } => format!(
                "Native lifecycle request completed. Current availability: {}.",
                record.lifecycle
            ),
        }
    }
}
impl Command {
    pub fn new(record: dto::Entity, action: Action) -> Result<Self, &'static str> {
        let trashed = record.lifecycle == "trashed";
        let valid = match action {
            Action::Delete => !trashed,
            Action::Restore => trashed && !permanent(&record.kind),
            Action::Archive | Action::Unarchive => {
                !trashed && record.kind == dto::EntityKind::Datasets
            }
        };
        if !valid || record.id.0.is_empty() || record.revision.0.is_empty() {
            return Err("This action is unavailable for the displayed record state.");
        }
        Ok(Self { record, action })
    }
    pub fn operation(&self) -> &'static str {
        self.action.operation()
    }
    pub fn consequences(&self) -> &'static str {
        match self.action {
            Action::Delete if permanent(&self.record.kind) => {
                "This permanently removes the empty space or project. It cannot be restored. The server rejects deletion while it contains protected records or dependencies."
            }
            Action::Delete => {
                "This moves the record to trash and may include dependent records in the same native deletion batch. Review its relationships first. File content is not purged by this action. Existing native history is retained."
            }
            Action::Restore => {
                "This restores the native deletion batch containing this record, using its original locations. Records deleted in an earlier batch stay in trash. Restoration may fail if an owner is missing or access has changed."
            }
            Action::Archive => {
                "This requests native archiving. Support depends on the configured storage backend. Completion reports the returned availability; a native no-op may leave it unchanged."
            }
            Action::Unarchive => {
                "This requests native unarchiving. Support depends on the configured storage backend. Use the returned availability to check whether the files can be read."
            }
        }
    }
    pub async fn send(&self, client: &Client, key: &str) -> Result<dto::Operation, UiError> {
        let r = &self.record;
        match self.action {
            Action::Delete => {
                client
                    .delete_entity(&r.kind, &r.id.0, key, &r.revision.0)
                    .await
            }
            Action::Restore => {
                client
                    .restore_entity(
                        &r.kind,
                        &r.id.0,
                        key,
                        &r.revision.0,
                        &dto::RestoreEntityRequest {
                            reason: Presence::Missing,
                            placement: Presence::Missing,
                        },
                    )
                    .await
            }
            Action::Archive | Action::Unarchive => {
                client
                    .change_entity_lifecycle(
                        &r.id.0,
                        key,
                        &r.revision.0,
                        &dto::LifecycleRequest {
                            action: if self.action == Action::Archive {
                                dto::LifecycleRequestAction::Archive
                            } else {
                                dto::LifecycleRequestAction::Unarchive
                            },
                            reason: Presence::Missing,
                        },
                    )
                    .await
            }
        }
    }
    pub fn accepted(&self, operation: &dto::Operation) -> Option<Outcome> {
        if operation.operation_id != self.operation()
            || operation.state != dto::OperationState::Completed
        {
            return None;
        }
        match (&operation.result, self.action) {
            (Presence::Present(dto::OperationResult::Deletion { value }), Action::Delete)
                if value.target_type == entity_kind(&self.record.kind)
                    && value.target_id == self.record.id
                    && value.purged == permanent(&self.record.kind) =>
            {
                Some(Outcome::Deleted((**value).clone()))
            }
            (
                Presence::Present(dto::OperationResult::Entity { value }),
                Action::Restore | Action::Archive | Action::Unarchive,
            ) if value.id == self.record.id
                && value.kind == self.record.kind
                && value.lifecycle != "trashed" =>
            {
                Some(Outcome::Updated {
                    action: self.action,
                    record: value.clone(),
                })
            }
            _ => None,
        }
    }
}
