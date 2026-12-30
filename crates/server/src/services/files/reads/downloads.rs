use super::*;
use openmis_coordination::publication::PinnedDownload;

pub struct OpenedFile {
    pub pinned: PinnedDownload,
    pub(super) access: StreamAccess,
    pub version: String,
}
pub(super) struct StreamAccess {
    pub file_id: String,
    pub owner: OwnerRef,
    pub current_owner: Option<OwnerRef>,
}
pub(super) fn owner(owner: &OwnerRef) -> Result<Owner, StorageError> {
    Ok(Owner {
        kind: match owner.kind.as_str() {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(StorageError::NotFound),
        },
        id: owner.id.clone(),
    })
}
impl AfsReadServices {
    pub async fn download_current(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        version: Option<&str>,
    ) -> Result<OpenedFile, StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            let binding = self
                .control
                .file_binding(id)
                .await
                .map_err(entries::control_error)?
                .ok_or(StorageError::NotFound)?;
            let owner = owner(&binding.owner)?;
            self.read(
                actor,
                now,
                &owner,
                Selection::Download(binding, version.map(str::to_owned)),
                false,
            )
            .await?
            .download
            .ok_or(StorageError::Unavailable)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    /// Stream continuity follows current owner permissions. A replacement within
    /// that owner may retain the pinned old bytes; a cross-owner move may not.
    pub async fn authorize_stream(
        &self,
        actor: &str,
        now: i64,
        download: &OpenedFile,
    ) -> Result<(), StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            // A publication can advance between the two optimistic checks.
            // Retry boundedly; unsafe barriers and revoked access still fail.
            for attempt in 0..3 {
                let result = self.authorize_pinned(actor, now, download).await;
                if attempt == 2 || result != Err(StorageError::Unavailable) {
                    return result;
                }
                tokio::task::yield_now().await;
            }
            Err(StorageError::Unavailable)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    async fn authorize_pinned(
        &self,
        actor: &str,
        now: i64,
        download: &OpenedFile,
    ) -> Result<(), StorageError> {
        let bound = &download.access;
        let mut owners = vec![bound.owner.clone()];
        if let Some(current) = &bound.current_owner
            && current != &bound.owner
        {
            owners.push(current.clone());
        }
        let mut before = Vec::new();
        let mut scopes = Vec::new();
        for selected in &owners {
            let observed = self
                .catalog
                .observe(actor, now, &owner(selected)?)
                .await?
                .ok_or(StorageError::NotFound)?;
            scopes.extend(observed.publication_scopes.clone());
            scopes.push(selected.scope());
            before.push(observed);
        }
        let permit = self
            .publication
            .enter_pinned_file(
                scopes,
                &bound.file_id,
                bound.current_owner.as_ref().unwrap_or(&bound.owner),
            )
            .await
            .map_err(guard_error)?;
        let current = self
            .control
            .file_binding(&bound.file_id)
            .await
            .map_err(entries::control_error)?
            .map(|b| b.owner);
        if current != bound.current_owner {
            return Err(StorageError::NotFound);
        }
        for (selected, before) in owners.iter().zip(before) {
            let after = self
                .catalog
                .observe(actor, now, &owner(selected)?)
                .await?
                .ok_or(StorageError::NotFound)?;
            if before != after {
                return Err(StorageError::Unavailable);
            }
        }
        self.publication
            .finish_pinned_file(permit)
            .await
            .map_err(guard_error)
    }
}
fn guard_error(error: openmis_coordination::publication::PublicationError) -> StorageError {
    match error {
        openmis_coordination::publication::PublicationError::Capacity => StorageError::Capacity,
        _ => StorageError::Unavailable,
    }
}
