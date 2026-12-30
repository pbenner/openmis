//! Private worker projection of an admitted ordered plan. It supplies stable
//! after-image identities before publication, including staged directories.
use super::{
    manifest::{Change, Kind},
    *,
};
use std::collections::BTreeMap;

/// Not a public read or a completion proof. These facts come from immutable
/// admitted intent; the normal journal and result verifier still certify bytes.
pub struct AdmittedProjection {
    pub before: Vec<StorageTree>,
    pub after: Vec<StorageTree>,
    pub objects: BTreeMap<String, ObjectIdentity>,
}
struct Source {
    staging: bool,
    path: String,
    version: StorageVersion,
}
fn contains(parent: &str, path: &str) -> bool {
    parent == path
        || path
            .strip_prefix(parent)
            .is_some_and(|tail| tail.starts_with('/'))
}
impl StorageParticipant {
    pub async fn admitted_projection(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<AdmittedProjection, StorageError> {
        self.matches(ticket)?;
        if ticket.generation_epoch != self.inner.settings.epoch {
            return Err(StorageError::StaleOwner);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let manifest = self.inner.store.pending_storage_projection(ticket).await?;
        self.blocking(move |inner| {
            let intent = manifest.ordered.as_ref().ok_or(StorageError::Invalid)?;
            let mut locations: BTreeMap<String, Source> = intent
                .before
                .iter()
                .flat_map(|tree| tree.entries())
                .map(|(path, version)| {
                    (
                        path.clone(),
                        Source {
                            staging: false,
                            path: path.clone(),
                            version: version.clone(),
                        },
                    )
                })
                .collect();
            for change in &manifest.changes {
                match change {
                    Change::Put { path, artifact, .. } => {
                        locations.retain(|p, _| !contains(path, p));
                        locations.insert(
                            path.clone(),
                            Source {
                                staging: true,
                                path: artifact.id.clone(),
                                version: artifact.version.clone(),
                            },
                        );
                        if artifact.version.kind == Kind::Directory
                            && let Some(tree) = manifest
                                .staged_trees
                                .iter()
                                .find(|tree| tree.root() == artifact.id)
                        {
                            for (original, version) in tree.entries() {
                                let suffix = original
                                    .strip_prefix(tree.root())
                                    .ok_or(StorageError::IntegrityIncident)?;
                                locations.insert(
                                    format!("{path}{suffix}"),
                                    Source {
                                        staging: true,
                                        path: original.clone(),
                                        version: version.clone(),
                                    },
                                );
                            }
                        }
                    }
                    Change::Move { source, target, .. } => {
                        let moved: Vec<_> = locations
                            .keys()
                            .filter(|path| contains(source, path))
                            .cloned()
                            .collect();
                        for path in moved {
                            let location = locations
                                .remove(&path)
                                .ok_or(StorageError::IntegrityIncident)?;
                            let suffix = path
                                .strip_prefix(source)
                                .ok_or(StorageError::IntegrityIncident)?;
                            if locations
                                .insert(format!("{target}{suffix}"), location)
                                .is_some()
                            {
                                return Err(StorageError::IntegrityIncident);
                            }
                        }
                    }
                    Change::Remove { path, .. } => locations.retain(|p, _| !contains(path, p)),
                }
            }
            let mut objects = BTreeMap::new();
            for (path, version) in intent.after.iter().flat_map(|tree| tree.entries()) {
                let source = locations.get(path).ok_or(StorageError::IntegrityIncident)?;
                // Replacement can inherit the old file's mode/group. Identity
                // is checked against the actual source, before those effects run.
                if !source.version.same_object(version) || source.version.digest != version.digest {
                    return Err(StorageError::IntegrityIncident);
                }
                let root = if source.staging {
                    &inner.roots.staging
                } else {
                    &inner.roots.native
                };
                let identity = root.object_identity(
                    &source.path,
                    &source.version,
                    inner.settings.max_file_bytes,
                )?;
                if objects.insert(path.clone(), identity).is_some() {
                    return Err(StorageError::IntegrityIncident);
                }
            }
            Ok(AdmittedProjection {
                before: intent.before.clone(),
                after: intent.after.clone(),
                objects,
            })
        })
        .await
    }
}
