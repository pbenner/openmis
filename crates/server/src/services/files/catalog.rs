use crate::services::native::failure;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    afs::{AfsAccess, AfsOwnerObservation, AfsOwnerWriter, PlannedAfsOwner, PlannedAfsOwners},
    storage::{AuxiliaryIdentity, AuxiliaryKind, CommittedLocation, DatasetCreatedNotification},
};
use openmis_coordination::{
    coordinator::{CoordinatorError, Validation, WriteSet},
    file_extensions::OwnerRef,
};
use openmis_domain::{entities::mutations::RecordClass, files::Owner};
use std::collections::BTreeSet;

#[derive(Clone)]
pub struct AuxiliaryParticipant {
    pub resource: String,
    pub identity: AuxiliaryIdentity,
}
#[derive(Clone)]
pub struct AfsCatalogSettings {
    pub main_resource: String,
    pub messages: AuxiliaryParticipant,
    pub pathinfo: AuxiliaryParticipant,
}
/// A location observed before byte staging. Locked native preparation must
/// resolve the same location; a changed catalog cannot redirect staged effects.
pub struct OwnerSelection {
    pub owner: Owner,
    pub access: AfsAccess,
    pub location: CommittedLocation,
}
pub struct AfsCatalog {
    settings: AfsCatalogSettings,
    writer: AfsOwnerWriter,
    access: AccessDirectory,
}
pub struct AfsCatalogPlan {
    settings: AfsCatalogSettings,
    access: AccessDirectory,
    owners: PlannedAfsOwners,
    notification: Option<DatasetCreatedNotification>,
    allocated: Vec<String>,
    scopes: Vec<String>,
}
impl AfsCatalog {
    pub fn settings(&self) -> &AfsCatalogSettings {
        &self.settings
    }
    pub fn location_for(
        &self,
        observed: &AfsOwnerObservation,
    ) -> Result<CommittedLocation, CoordinatorError> {
        self.writer.location_for(observed).map_err(failure)
    }
    pub fn new(
        settings: AfsCatalogSettings,
        writer: AfsOwnerWriter,
        access: AccessDirectory,
    ) -> Result<Self, CoordinatorError> {
        let resources = [
            &settings.main_resource,
            &settings.messages.resource,
            &settings.pathinfo.resource,
        ];
        if resources.iter().collect::<BTreeSet<_>>().len() != resources.len()
            || resources.iter().any(|r| {
                r.is_empty()
                    || r.len() > 128
                    || !r
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
            || settings.messages.identity.kind != AuxiliaryKind::Messages
            || settings.pathinfo.identity.kind != AuxiliaryKind::PathInfo
        {
            return Err(CoordinatorError::Invalid);
        }
        Ok(Self {
            settings,
            writer,
            access,
        })
    }
    /// Includes unchanged auxiliary databases: a native file edit must never
    /// silently omit a configured participant just because it has no row delta.
    pub fn databases(&self) -> Vec<String> {
        vec![
            self.settings.main_resource.clone(),
            self.settings.messages.resource.clone(),
            self.settings.pathinfo.resource.clone(),
        ]
    }
    pub async fn prepare(
        &self,
        validation: &mut Validation,
        actor: &str,
        selections: Vec<OwnerSelection>,
    ) -> Result<AfsCatalogPlan, CoordinatorError> {
        for auxiliary in [&self.settings.messages, &self.settings.pathinfo] {
            verify_auxiliary(auxiliary, validation.connection(&auxiliary.resource)?).await?;
        }
        let owners = self
            .writer
            .prepare_batch_in(
                validation.connection(&self.settings.main_resource)?,
                actor,
                selections
                    .iter()
                    .map(|s| (s.owner.clone(), s.access))
                    .collect(),
            )
            .await
            .map_err(failure)?;
        super::verification::require_no_index(
            validation.connection(&self.settings.pathinfo.resource)?,
            &owners
                .owners()
                .iter()
                .map(|o| o.dataset_code().to_owned())
                .collect::<Vec<_>>(),
        )
        .await?;
        for owner in owners.owners() {
            if selections
                .iter()
                .find(|s| &s.owner == owner.owner())
                .is_none_or(|s| &s.location != owner.location())
            {
                return Err(CoordinatorError::Precondition);
            }
        }
        // A file command can create at most its destination FILES dataset; a
        // copy/move source must already exist. Grouping arbitrary registrations
        // requires a distinct native notification plan and is not accepted here.
        let fresh: Vec<_> = owners
            .owners()
            .iter()
            .filter(|o| o.creates_dataset())
            .collect();
        if fresh.len() > 1 {
            return Err(CoordinatorError::Invalid);
        }
        let notification = if let Some(owner) = fresh.first() {
            Some(
                DatasetCreatedNotification::prepare_in(
                    validation.connection(&self.settings.messages.resource)?,
                    self.settings.messages.identity.clone(),
                    owner.dataset_code(),
                )
                .await
                .map_err(failure)?,
            )
        } else {
            None
        };
        let mut allocated: Vec<_> = owners
            .owners()
            .iter()
            .flat_map(|o| o.allocated_ids().iter().cloned())
            .collect();
        if let Some(notification) = &notification {
            allocated.extend(notification.allocated_ids().iter().cloned());
        }
        let mut scopes = BTreeSet::new();
        for owner in owners.owners() {
            scopes.extend(owner.publication_scopes().iter().cloned());
            let kind = match owner.owner().kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(CoordinatorError::Invalid),
            };
            scopes.insert(
                OwnerRef {
                    kind: kind.into(),
                    id: owner.owner().id.clone(),
                }
                .scope(),
            );
        }
        Ok(AfsCatalogPlan {
            settings: self.settings.clone(),
            access: self.access.clone(),
            owners,
            notification,
            allocated,
            scopes: scopes.into_iter().collect(),
        })
    }
}
async fn verify_auxiliary(
    participant: &AuxiliaryParticipant,
    connection: &mut sqlx::PgConnection,
) -> Result<(), CoordinatorError> {
    participant
        .identity
        .verify_in(connection)
        .await
        .map_err(|e| {
            if e == openmis_compatibility::openbis_7_0::storage::StorageError::Unavailable {
                CoordinatorError::Unavailable
            } else {
                CoordinatorError::Invalid
            }
        })
}
impl AfsCatalogPlan {
    pub fn verification(&self) -> Result<super::AfsCatalogVerification, CoordinatorError> {
        super::AfsCatalogVerification::capture(&self.owners, self.notification.as_ref())
    }
    pub fn owners(&self) -> &[PlannedAfsOwner] {
        self.owners.owners()
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub async fn apply(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.owners
            .apply_in(writes.connection(&self.settings.main_resource)?)
            .await
            .map_err(failure)?;
        if let Some(notification) = &mut self.notification {
            notification
                .apply_in(writes.connection(&self.settings.messages.resource)?)
                .await
                .map_err(failure)?;
        }
        Ok(())
    }
    pub async fn recheck(&self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.owners
            .recheck_in(
                writes.connection(&self.settings.main_resource)?,
                &self.access,
            )
            .await
            .map_err(failure)?;
        if let Some(notification) = &self.notification {
            notification
                .recheck_in(writes.connection(&self.settings.messages.resource)?)
                .await
                .map_err(failure)?;
        }
        for auxiliary in [&self.settings.messages, &self.settings.pathinfo] {
            verify_auxiliary(auxiliary, writes.connection(&auxiliary.resource)?).await?;
        }
        super::verification::require_no_index(
            writes.connection(&self.settings.pathinfo.resource)?,
            &self
                .owners
                .owners()
                .iter()
                .map(|o| o.dataset_code().to_owned())
                .collect::<Vec<_>>(),
        )
        .await?;
        Ok(())
    }
}
