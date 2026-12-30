//! Space/project edits use the same explicit choices without fabricating a metadata type.
use super::{
    reconcile::{Choice, Key, Row},
    save::Intent,
};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::collections::BTreeMap;
#[derive(Clone)]
pub struct WorkspaceDraft {
    pub original: dto::Entity,
    pub description: Presence<Nullable<String>>,
    pub placement: Option<dto::Placement>,
}
impl WorkspaceDraft {
    pub fn new(record: dto::Entity) -> Self {
        let placement = match &record.placement {
            Presence::Present(Nullable::Value(p)) => Some(p.clone()),
            _ => None,
        };
        Self {
            original: record,
            description: Presence::Missing,
            placement,
        }
    }
    pub fn intent(&self) -> Result<Intent, &'static str> {
        let original = match &self.original.placement {
            Presence::Present(Nullable::Value(p)) => Some(p),
            _ => None,
        };
        let changed = self.placement.as_ref() != original;
        if self.description.is_missing() && !changed {
            return Err("There are no changes to save.");
        }
        if changed
            && (self.original.kind != dto::EntityKind::Projects
                || self.placement.as_ref().is_none_or(|p| {
                    p.kind != dto::PlacementKind::Space
                        || !matches!(&p.parent_id,Presence::Present(id) if !id.0.is_empty())
                }))
        {
            return Err("Choose an accessible space for this project.");
        }
        Ok(Intent::Update {
            kind: self.original.kind.clone(),
            id: self.original.id.0.clone(),
            revision: self.original.revision.0.clone(),
            input: dto::UpdateEntityRequest {
                code: Presence::Missing,
                description: self.description.clone(),
                placement: if changed {
                    self.placement
                        .clone()
                        .map(Presence::Present)
                        .unwrap_or_default()
                } else {
                    Presence::Missing
                },
                properties: Presence::Missing,
                metadata: Presence::Missing,
                process_context: Presence::Missing,
            },
        })
    }
}
#[derive(Clone)]
pub struct WorkspaceReview {
    latest: WorkspaceDraft,
    description: Presence<Nullable<String>>,
    placement: Option<dto::Placement>,
    pub rows: Vec<Row>,
    pub discarded: bool,
}
fn text(value: &Presence<Nullable<String>>) -> String {
    match value {
        Presence::Present(Nullable::Value(s)) if s.is_empty() => "\"\" (empty text)".into(),
        Presence::Present(Nullable::Value(s)) => s.clone(),
        Presence::Present(Nullable::Null) => "Unset".into(),
        Presence::Missing => "Not available".into(),
    }
}
impl WorkspaceReview {
    pub fn new(
        local: WorkspaceDraft,
        latest: dto::Entity,
        placement_allowed: bool,
    ) -> Result<Self, &'static str> {
        if latest.id != local.original.id
            || latest.kind != local.original.kind
            || !matches!(
                latest.kind,
                dto::EntityKind::Spaces | dto::EntityKind::Projects
            )
        {
            return Err("The workspace changed. Reopen its current form.");
        }
        let mut rows = Vec::new();
        if !local.description.is_missing() {
            rows.push(Row {
                key: Key::Description,
                label: "Description".into(),
                latest: text(&latest.description),
                local: text(&local.description),
            });
        }
        let original = WorkspaceDraft::new(local.original.clone());
        let latest = WorkspaceDraft::new(latest);
        let moved = original.placement != local.placement;
        if moved && placement_allowed {
            rows.push(Row {
                key: Key::Placement,
                label: "Destination".into(),
                latest: super::reconcile::place_text(latest.placement.as_ref()),
                local: super::reconcile::place_text(local.placement.as_ref()),
            });
        }
        Ok(Self {
            latest,
            description: local.description,
            placement: if placement_allowed {
                local.placement
            } else {
                None
            },
            rows,
            discarded: moved && !placement_allowed,
        })
    }
    pub fn resolve(&self, choices: &BTreeMap<Key, Choice>) -> Result<WorkspaceDraft, &'static str> {
        if choices.len() != self.rows.len()
            || self.rows.iter().any(|r| !choices.contains_key(&r.key))
        {
            return Err("Choose which value to use for every retained input.");
        }
        let mut draft = self.latest.clone();
        if choices.get(&Key::Description) == Some(&Choice::Local) {
            draft.description = self.description.clone();
        }
        if choices.get(&Key::Placement) == Some(&Choice::Local) {
            draft.placement = self.placement.clone();
        }
        Ok(draft)
    }
}
