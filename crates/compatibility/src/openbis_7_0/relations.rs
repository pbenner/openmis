//! Semantic references and provenance relations in the pinned native catalog.
mod identity;
pub(crate) mod query;
mod reader;
mod types;
pub use crate::openbis_7_0::mutations::relations::{
    PlannedRelation, RelationCommand, RelationWriter,
};
pub use identity::NativeRelationKey;
pub use reader::RelationReader;
pub use types::*;
