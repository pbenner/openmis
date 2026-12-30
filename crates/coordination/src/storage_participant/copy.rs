//! Bounded copies from an explicitly selected committed version into private
//! staging. This creates no native file or successful publication receipt.
use super::{
    StagedContent, StorageError, StorageParticipant, StorageVersion, filesystem, manifest,
};
use rustix::fs::{Mode, OFlags};

impl StorageParticipant {
    /// Trusted workers must authorize and publication-check the selected source.
    /// Its version comes from `inspect`, with a verified digest. The destination
    /// is an opaque staged artifact, published only by a coordinated intent.
    pub async fn stage_copy(
        &self,
        source: &str,
        expected: &StorageVersion,
    ) -> Result<StagedContent, StorageError> {
        self.stage_copy_from(self, source, expected).await
    }
    /// Copy an exact committed version from another configured participant. Both
    /// participants must belong to this installation and writer generation. The
    /// caller must retain a source inventory as a participant in the decision,
    /// including when the source has no filesystem changes of its own.
    pub async fn stage_copy_from(
        &self,
        source_participant: &StorageParticipant,
        source: &str,
        expected: &StorageVersion,
    ) -> Result<StagedContent, StorageError> {
        let source = manifest::path(source)?;
        if expected.kind != manifest::Kind::File || expected.digest.is_none() {
            return Err(StorageError::Invalid);
        }
        if expected.uid != self.inner.settings.owner_uid {
            return Err(StorageError::UnsupportedLayout);
        }
        if self.inner.settings.installation != source_participant.inner.settings.installation
            || self.inner.settings.epoch != source_participant.inner.settings.epoch
        {
            return Err(StorageError::StaleOwner);
        }
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        source_participant
            .inner
            .store
            .storage_owner(
                &source_participant.inner.binding,
                source_participant.inner.settings.epoch,
                false,
            )
            .await?;
        let source_budget = if std::sync::Arc::ptr_eq(&self.inner, &source_participant.inner) {
            None
        } else {
            Some(
                source_participant
                    .inner
                    .budget
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| StorageError::Busy)?,
            )
        };
        let source_inner = source_participant.inner.clone();
        let id = self.inner.store.storage_token().await?;
        let expected = expected.clone();
        self.blocking(move |inner| {
            let _source_budget = source_budget;
            let max_file = inner
                .settings
                .max_file_bytes
                .min(source_inner.settings.max_file_bytes);
            let mut file =
                source_inner
                    .roots
                    .native
                    .file(&source, OFlags::RDONLY, Mode::empty())?;
            if !expected.same_metadata(&filesystem::pinned_version(&file, max_file)?) {
                return Err(StorageError::Conflict);
            }
            let mut settings = inner.settings.clone();
            settings.owner_gid = expected.gid;
            settings.new_file_mode = expected.mode;
            settings.max_file_bytes = max_file;
            let image = inner.roots.stage_file(&id, &mut file, &settings)?;
            let check = (|| {
                if image.0.version.digest != expected.digest
                    || image.0.version.size != expected.size
                    || !expected
                        .same_metadata(&filesystem::pinned_version(&file, settings.max_file_bytes)?)
                    || source_inner
                        .roots
                        .native
                        .version(&source, false, settings.max_file_bytes)?
                        .as_ref()
                        .is_none_or(|v| !expected.same_metadata(v))
                {
                    return Err(StorageError::Conflict);
                }
                Ok(())
            })();
            if let Err(error) = check {
                // This new artifact was never returned or admitted. Preserve any
                // unexpected identity instead of deleting a different object.
                inner.roots.staging.remove(&image.0.id, &image.0.version)?;
                return Err(error);
            }
            Ok(image)
        })
        .await
    }
}
