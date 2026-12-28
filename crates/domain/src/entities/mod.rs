//! Research entities retain native identities and unknown/absent values. Public
//! wire serialization and physical database keys belong to their adapters.
pub mod dataset;
pub mod history;
pub mod lifecycle;
pub mod mutations;
pub mod organization;
pub mod research;
pub mod values;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribution {
    pub actor_id: String,
    pub at_unix_micros: i64,
}

/// Older native rows can have a modification time without a recorded modifier.
/// Preserve that absence; never attribute the change to the current reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modification {
    pub actor_id: Option<String>,
    pub at_unix_micros: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityError {
    InvalidIdentity,
}
impl std::fmt::Display for EntityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid native entity identity")
    }
}
impl std::error::Error for EntityError {}

pub(crate) fn identity(value: &str) -> Result<(), EntityError> {
    if value.is_empty() || value.contains('\0') {
        Err(EntityError::InvalidIdentity)
    } else {
        Ok(())
    }
}
