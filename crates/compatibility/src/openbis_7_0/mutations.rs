//! Native mutation primitives. The coordinator adapter supplies locked native
//! transactions and durable intent; these primitives never grant write ownership.
pub(crate) mod afs;
pub mod identifiers;
pub(crate) mod lifecycle;
mod locking;
mod native_rules;
pub mod workspace;
pub use native_rules::NativeMutationRules;
mod organization;
pub mod property_rows;
pub mod property_storage;
pub(crate) mod relations;
mod research;
pub(crate) mod transaction;
pub use organization::{OrganizationCommand, OrganizationWriter, PlannedOrganization};
pub use research::{
    CreatePlacement, CreationKind, DatasetOwner, Metadata, Movement, PhysicalRegistration,
    PlannedCreation, PlannedResearch, PropertyPatch, ResearchCreation, ResearchUpdate,
    ResearchWriter,
};

impl From<openmis_domain::metadata::validation::ValidationError> for MutationError {
    fn from(error: openmis_domain::metadata::validation::ValidationError) -> Self {
        use openmis_domain::metadata::validation::Reason;
        match error.reason {
            Reason::Protected => Self::Protected,
            Reason::UnverifiedBehavior | Reason::UnverifiedAncestry => Self::Unsupported,
            Reason::ReferenceUnavailable => Self::NotFound,
            Reason::UniqueConflict => Self::Conflict,
            Reason::Unavailable => Self::Unavailable,
            _ => Self::Invalid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationError {
    Invalid,
    NotFound,
    Forbidden,
    Protected,
    Conflict,
    Precondition,
    Busy,
    Unavailable,
    Changed,
    Unsupported,
}
impl std::fmt::Display for MutationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native mutation: {self:?}")
    }
}
impl std::error::Error for MutationError {}
impl From<identifiers::AllocationError> for MutationError {
    fn from(error: identifiers::AllocationError) -> Self {
        use identifiers::AllocationError::*;
        match error {
            Invalid => Self::Invalid,
            Busy => Self::Busy,
            Changed => Self::Changed,
            Unsupported => Self::Unsupported,
            Exhausted => Self::Conflict,
            Unavailable => Self::Unavailable,
        }
    }
}
pub(super) fn database_error(error: sqlx::Error) -> MutationError {
    match error.as_database_error().and_then(|e| e.code()).as_deref() {
        Some("55P03" | "40P01" | "57014") => MutationError::Busy,
        Some("23505" | "40001") => MutationError::Conflict,
        Some("23514" | "23503" | "23502" | "22001") => MutationError::Invalid,
        _ => MutationError::Unavailable,
    }
}
