use super::NativeRelationKey;
use openmis_domain::relations::{Endpoint, Relation, RelationKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Incoming,
    Outgoing,
    Both,
}
#[derive(Debug, Clone)]
pub struct RelationCursor {
    pub(super) after: NativeRelationKey,
    pub(super) root: Endpoint,
    pub(super) direction: Direction,
    pub(super) kind: Option<RelationKind>,
    pub(super) principal: String,
    pub(super) revision: String,
}
// Only opaque control-store cursor tokens cross HTTP. This serde representation
// persists a checkpoint without adding serialization dependencies to the domain.
impl serde::Serialize for RelationCursor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use openmis_domain::metadata::definitions::EntityKind;
        let root = match self.root.kind {
            EntityKind::Collection => "collections",
            EntityKind::Object => "objects",
            EntityKind::Dataset => "datasets",
        };
        let direction = match self.direction {
            Direction::Incoming => "incoming",
            Direction::Outgoing => "outgoing",
            Direction::Both => "both",
        };
        let kind = self.kind.map(|k| match k {
            RelationKind::SemanticReference => "semantic_reference",
            RelationKind::ParentChild => "parent_child",
        });
        (
            self.after.encode().map_err(serde::ser::Error::custom)?,
            root,
            &self.root.id,
            direction,
            kind,
            &self.principal,
            &self.revision,
        )
            .serialize(serializer)
    }
}
impl<'de> serde::Deserialize<'de> for RelationCursor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use openmis_domain::metadata::definitions::EntityKind;
        let (after, root, id, direction, kind, principal, revision) =
            <(
                String,
                String,
                String,
                String,
                Option<String>,
                String,
                String,
            )>::deserialize(deserializer)?;
        let invalid = || serde::de::Error::custom("invalid native relation checkpoint");
        Ok(Self {
            after: NativeRelationKey::parse(&after).map_err(|_| invalid())?,
            root: Endpoint {
                kind: match root.as_str() {
                    "collections" => EntityKind::Collection,
                    "objects" => EntityKind::Object,
                    "datasets" => EntityKind::Dataset,
                    _ => return Err(invalid()),
                },
                id,
            },
            direction: match direction.as_str() {
                "incoming" => Direction::Incoming,
                "outgoing" => Direction::Outgoing,
                "both" => Direction::Both,
                _ => return Err(invalid()),
            },
            kind: match kind.as_deref() {
                None => None,
                Some("semantic_reference") => Some(RelationKind::SemanticReference),
                Some("parent_child") => Some(RelationKind::ParentChild),
                _ => return Err(invalid()),
            },
            principal,
            revision,
        })
    }
}
#[derive(Debug, Clone)]
pub struct RelationBrowse {
    pub after: Option<RelationCursor>,
    pub limit: u32,
    pub direction: Direction,
    pub kind: Option<RelationKind>,
}
impl RelationBrowse {
    pub fn first(limit: u32) -> Self {
        Self {
            after: None,
            limit,
            direction: Direction::Both,
            kind: None,
        }
    }
}
#[derive(Debug)]
pub struct RelationPage {
    pub items: Vec<Relation>,
    pub next: Option<RelationCursor>,
    pub revision: String,
}
