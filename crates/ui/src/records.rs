//! Research navigation uses opaque, encoded identifiers and public entity kinds.
use openmis_contracts::dto;
pub fn kind(value: &str) -> Option<dto::EntityKind> {
    Some(match value {
        "spaces" => dto::EntityKind::Spaces,
        "projects" => dto::EntityKind::Projects,
        "collections" => dto::EntityKind::Collections,
        "objects" => dto::EntityKind::Objects,
        "datasets" => dto::EntityKind::Datasets,
        _ => return None,
    })
}
pub fn label(kind: &dto::EntityKind) -> &'static str {
    match kind {
        dto::EntityKind::Spaces => "Spaces",
        dto::EntityKind::Projects => "Projects",
        dto::EntityKind::Collections => "Collections",
        dto::EntityKind::Objects => "Objects",
        dto::EntityKind::Datasets => "Datasets",
    }
}
pub fn link(kind: &dto::EntityKind, id: &str) -> String {
    format!(
        "/records/{}/id/{}",
        crate::transport::records::entity_kind(kind),
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn new_link(kind: &dto::EntityKind) -> String {
    format!(
        "/records/{}/create",
        crate::transport::records::entity_kind(kind)
    )
}
pub fn edit_link(kind: &dto::EntityKind, id: &str) -> String {
    format!("{}/edit", link(kind, id))
}
pub fn placement_kind(name: &str) -> Option<dto::PlacementKind> {
    Some(match name {
        "shared" => dto::PlacementKind::Shared,
        "space" => dto::PlacementKind::Space,
        "project" => dto::PlacementKind::Project,
        "collection" => dto::PlacementKind::Collection,
        "object" => dto::PlacementKind::Object,
        _ => return None,
    })
}
pub fn placement_name(kind: &dto::PlacementKind) -> &'static str {
    match kind {
        dto::PlacementKind::Shared => "shared",
        dto::PlacementKind::Space => "space",
        dto::PlacementKind::Project => "project",
        dto::PlacementKind::Collection => "collection",
        dto::PlacementKind::Object => "object",
    }
}
pub fn placement_label(kind: &dto::PlacementKind) -> &'static str {
    match kind {
        dto::PlacementKind::Shared => "Shared",
        dto::PlacementKind::Space => "Space",
        dto::PlacementKind::Project => "Project",
        dto::PlacementKind::Collection => "Collection",
        dto::PlacementKind::Object => "Object",
    }
}
pub fn parent_kind(kind: &dto::PlacementKind) -> Option<dto::EntityKind> {
    match kind {
        dto::PlacementKind::Shared => None,
        dto::PlacementKind::Space => Some(dto::EntityKind::Spaces),
        dto::PlacementKind::Project => Some(dto::EntityKind::Projects),
        dto::PlacementKind::Collection => Some(dto::EntityKind::Collections),
        dto::PlacementKind::Object => Some(dto::EntityKind::Objects),
    }
}

/// Canonical lists have no index status; derived lists must report readiness
/// before an empty page can be presented as complete or used by a destination picker.
pub fn listing_readiness_notice(page: &dto::PageInfo) -> Option<&'static str> {
    match page.index_status {
        openmis_contracts::values::Presence::Missing
        | openmis_contracts::values::Presence::Present(dto::PageInfoIndexStatus::Ready) => None,
        _ => Some(crate::search::Readiness::from_page(page).message()),
    }
}
