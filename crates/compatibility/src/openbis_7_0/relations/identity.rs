use crate::openbis_7_0::records::ReadError;
use openmis_domain::metadata::definitions::EntityKind;

/// Native tables use different identities. Dataset edges have no sequence ID;
/// neither a timestamp nor an invented control-database row replaces their key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRelationKey {
    Semantic {
        owner: EntityKind,
        property: i64,
    },
    ObjectProvenance(i64),
    DatasetProvenance {
        parent: i64,
        child: i64,
        relationship: i64,
    },
}
impl NativeRelationKey {
    pub fn encode(self) -> Result<String, ReadError> {
        let (_, first, second, third) = self.order_key();
        if first <= 0
            || (matches!(self, Self::DatasetProvenance { .. }) && (second <= 0 || third <= 0))
        {
            return Err(ReadError::Invalid);
        }
        Ok(match self {
            Self::Semantic { owner, property } => format!(
                "rel1-s{}-{property}",
                match owner {
                    EntityKind::Collection => "c",
                    EntityKind::Object => "o",
                    EntityKind::Dataset => "d",
                }
            ),
            Self::ObjectProvenance(id) => format!("rel1-po-{id}"),
            Self::DatasetProvenance {
                parent,
                child,
                relationship,
            } => format!("rel1-pd-{parent}-{child}-{relationship}"),
        })
    }
    pub fn parse(id: &str) -> Result<Self, ReadError> {
        if id.len() > 128 {
            return Err(ReadError::Invalid);
        }
        let parts: Vec<_> = id.split('-').collect();
        let positive = |text: &str| {
            text.parse::<i64>()
                .ok()
                .filter(|n| *n > 0 && n.to_string() == text)
                .ok_or(ReadError::Invalid)
        };
        let key = match parts.as_slice() {
            ["rel1", "sc", value] => Self::Semantic {
                owner: EntityKind::Collection,
                property: positive(value)?,
            },
            ["rel1", "so", value] => Self::Semantic {
                owner: EntityKind::Object,
                property: positive(value)?,
            },
            ["rel1", "sd", value] => Self::Semantic {
                owner: EntityKind::Dataset,
                property: positive(value)?,
            },
            ["rel1", "po", value] => Self::ObjectProvenance(positive(value)?),
            ["rel1", "pd", parent, child, relationship] => Self::DatasetProvenance {
                parent: positive(parent)?,
                child: positive(child)?,
                relationship: positive(relationship)?,
            },
            _ => return Err(ReadError::Invalid),
        };
        if key.encode()? != id {
            return Err(ReadError::Invalid);
        }
        Ok(key)
    }
    /// Stable keyset order across the five native relation sources.
    pub fn order_key(self) -> (i32, i64, i64, i64) {
        match self {
            Self::Semantic { owner, property } => (
                match owner {
                    EntityKind::Collection => 0,
                    EntityKind::Object => 1,
                    EntityKind::Dataset => 2,
                },
                property,
                0,
                0,
            ),
            Self::ObjectProvenance(id) => (3, id, 0, 0),
            Self::DatasetProvenance {
                parent,
                child,
                relationship,
            } => (4, parent, child, relationship),
        }
    }
}
