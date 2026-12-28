//! All configured native databases must verify before this inventory is usable.
//! The caller derives this explicit list from its pinned installation manifest;
//! this module never guesses databases from names or a process working directory.
use super::{ParticipantError, PgParticipant, PgParticipantSettings};
use std::collections::{BTreeMap, BTreeSet};

pub struct PgInventory {
    participants: BTreeMap<String, PgParticipant>,
}
impl PgInventory {
    pub async fn connect(settings: Vec<PgParticipantSettings>) -> Result<Self, ParticipantError> {
        if settings.is_empty() || settings.len() > 256 {
            return Err(ParticipantError::Invalid);
        }
        let mut resources = BTreeSet::new();
        let mut databases = BTreeSet::new();
        let mut budgets = BTreeMap::new();
        for item in &settings {
            if !resources.insert(&item.resource)
                || !databases.insert((&item.system_identifier, &item.database))
                || budgets
                    .insert(&item.system_identifier, item.prepare_budget)
                    .is_some_and(|budget| budget != item.prepare_budget)
            {
                return Err(ParticipantError::Invalid);
            }
        }
        let mut participants = BTreeMap::new();
        for item in settings {
            let resource = item.resource.clone();
            participants.insert(resource, PgParticipant::connect(item).await?);
        }
        Ok(Self { participants })
    }
    pub fn resources(&self) -> impl Iterator<Item = &str> {
        self.participants.keys().map(String::as_str)
    }
    pub(crate) fn database_names(&self) -> BTreeSet<&str> {
        self.participants
            .values()
            .map(PgParticipant::database_name)
            .collect()
    }
    pub fn get(&self, resource: &str) -> Option<&PgParticipant> {
        self.participants.get(resource)
    }
}
