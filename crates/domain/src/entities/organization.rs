//! A space code is its public native identity. A project's permanent identity
//! survives a move; its code is unique only within its current space.
use super::{Attribution, EntityError, Modification, identity};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub id: String,
    pub code: String,
    pub description: Option<String>,
    pub revision: String,
    pub created: Attribution,
    pub frozen: bool,
    pub frozen_for_projects: bool,
    pub frozen_for_objects: bool,
}
impl Space {
    pub fn validate_identity(&self) -> Result<(), EntityError> {
        identity(&self.id)?;
        identity(&self.created.actor_id)?;
        if self.id != self.code {
            return Err(EntityError::InvalidIdentity);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub space: String,
    pub code: String,
    pub description: Option<String>,
    pub revision: String,
    pub created: Attribution,
    pub modified: Modification,
    pub leader_id: Option<String>,
    pub version: Option<i32>,
    pub frozen: bool,
    pub frozen_for_collections: bool,
    pub frozen_for_objects: bool,
    pub space_frozen_for_projects: bool,
}
impl Project {
    pub fn validate_identity(&self) -> Result<(), EntityError> {
        for value in [&self.id, &self.space, &self.code, &self.created.actor_id] {
            identity(value)?;
        }
        if let Some(leader) = &self.leader_id {
            identity(leader)?;
        }
        if let Some(modifier) = &self.modified.actor_id {
            identity(modifier)?;
        }
        Ok(())
    }

    /// Exact native uniqueness scope; no case-folding or identifier rewriting.
    pub fn code_key(&self) -> (&str, &str) {
        (&self.space, &self.code)
    }
}
