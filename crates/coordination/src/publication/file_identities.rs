use super::*;
use crate::file_identities::{FileBinding, FileObservation};
use std::collections::BTreeSet;

impl Publication {
    /// Persist at most one API page of authorized native observations. A stale
    /// permit cannot overwrite a binding published by a newer file operation.
    /// The caller still finishes the permit before exposing these IDs.
    pub async fn observe_file_identities(
        &self,
        permit: &RecordPermit,
        observations: Vec<FileObservation>,
    ) -> Result<Vec<FileBinding>, PublicationError> {
        if observations.len() > 256 {
            return Err(PublicationError::Capacity);
        }
        tokio::time::timeout(self.limits.deadline, async {
            let mut keys = BTreeSet::new();
            let mut paths = BTreeSet::new();
            let mut scopes = BTreeSet::new();
            let mut bindings = Vec::new();
            for observation in observations {
                let key = observation.object.key();
                if !keys.insert((observation.resource.clone(), key.clone()))
                    || !paths.insert((
                        observation.owner.kind.clone(),
                        observation.owner.id.clone(),
                        observation.logical_path.clone(),
                    ))
                {
                    return Err(PublicationError::Invalid);
                }
                scopes.insert(observation.owner.scope());
                scopes.insert(
                    openmis_compatibility::openbis_7_0::storage::storage_resource(
                        &observation.resource,
                    ),
                );
                bindings.push(FileBinding {
                    id: "observed".into(),
                    owner: observation.owner,
                    resource: observation.resource,
                    logical_path: observation.logical_path,
                    object_key: key,
                });
            }
            let mut tx = self
                .store
                .pool
                .begin()
                .await
                .map_err(|_| PublicationError::Unavailable)?;
            permit
                .lock_file_observation(self, &mut tx, &scopes.into_iter().collect::<Vec<_>>())
                .await?;
            let mut result = Vec::new();
            for binding in bindings {
                result.push(
                    crate::file_identities::observe_in(&mut tx, binding)
                        .await
                        .map_err(|error| match error {
                            crate::management::ManagementError::Invalid => {
                                PublicationError::Invalid
                            }
                            crate::management::ManagementError::Unavailable => {
                                PublicationError::Unavailable
                            }
                            _ => PublicationError::Verification,
                        })?,
                );
            }
            tx.commit()
                .await
                .map_err(|_| PublicationError::Unavailable)?;
            Ok(result)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
    }
}
