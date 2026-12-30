//! Adapters for the pinned 7.0.0 native catalog. Unsupported inputs are explicit errors.
pub mod access;
pub mod access_mutations;
pub mod access_records;
pub mod afs;
pub mod bam_behaviors;
pub mod behaviors;
pub mod datasets;
pub mod definitions;
pub mod history;
pub mod lifecycle;
pub mod model_inspection;
pub mod model_mutations;
pub mod model_projection;
pub mod mutations;
pub mod organization;
mod properties;
pub mod receipts;
pub mod records;
pub mod relations;
pub mod research;
pub mod storage;

use openmis_domain::authorization::Resource;

/// Internal mapping, never a public wire representation. Native technical keys
/// are needed for grants and foreign keys; public IDs remain those of openBIS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRecord<T> {
    pub technical_id: i64,
    pub scope: Resource,
    pub entity: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDefinition<T> {
    pub technical_id: i64,
    pub entity: T,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingError {
    Unavailable,
    InvalidNativeRow,
    InvalidBudget,
    UnsupportedValue,
}
impl std::fmt::Display for MappingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native mapping: {self:?}")
    }
}
impl std::error::Error for MappingError {}
