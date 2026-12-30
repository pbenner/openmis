use super::downloads::{StreamAccess, owner};
use super::*;
use openmis_coordination::{file_extensions::CapturedVersion, publication::RecordPermit};
use openmis_domain::files::LogicalPath;

impl AfsReadServices {
    pub async fn download_version(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        version: Option<&str>,
    ) -> Result<OpenedFile, StorageError> {
        tokio::time::timeout(self.settings.deadline, async {
            let captured = match version {
                Some(version) => self
                    .control
                    .captured_file_version(id, version)
                    .await
                    .map_err(entries::control_error)?,
                None => None,
            };
            let Some(captured) = captured else {
                return self.download_current(actor, now, id, version).await;
            };
            let current_owner = self
                .control
                .file_binding(id)
                .await
                .map_err(entries::control_error)?
                .map(|binding| binding.owner);
            let current_view = match &current_owner {
                Some(owner_ref) => Some(self.owner_view(actor, now, &owner(owner_ref)?).await?),
                None => None,
            };
            let owner = owner(&captured.owner)?;
            let opened = self
                .read(
                    actor,
                    now,
                    &owner,
                    Selection::Snapshot(captured, current_owner.clone()),
                    false,
                )
                .await?
                .download
                .ok_or(StorageError::Unavailable)?;
            if let Some(before) = current_view {
                let current = current_owner.as_ref().ok_or(StorageError::Unavailable)?;
                if before.revision
                    != self
                        .owner_view(actor, now, &downloads::owner(current)?)
                        .await?
                        .revision
                {
                    return Err(StorageError::Unavailable);
                }
            }
            self.authorize_stream(actor, now, &opened).await?;
            Ok(opened)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub(super) async fn pin_snapshot(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        captured: CapturedVersion,
        current_owner: Option<OwnerRef>,
    ) -> Result<OpenedFile, StorageError> {
        let location = view
            .owner
            .location
            .as_ref()
            .ok_or(StorageError::Unavailable)?;
        let tree = view.tree.as_ref().ok_or(StorageError::Unavailable)?;
        let selected = openmis_coordination::afs::snapshots::locate_for_download(
            &captured.file.storage_reference,
            &captured.file.version,
            &location.resource,
            &location.relative_directory,
            tree,
        )
        .map_err(|_| StorageError::Unavailable)?
        .ok_or(StorageError::Unavailable)?;
        let relative = selected
            .path
            .strip_prefix(&location.relative_directory)
            .ok_or(StorageError::Unavailable)?;
        let logical = LogicalPath::parse(relative).map_err(|_| StorageError::Unavailable)?;
        let pinned = self
            .files
            .pin_version(permit, location, &logical, selected.version, None)
            .await?;
        if pinned.len() != captured.file.size_bytes {
            return Err(StorageError::Unavailable);
        }
        Ok(OpenedFile {
            pinned,
            version: captured.file.version,
            access: StreamAccess {
                file_id: captured.file.file_id,
                owner: captured.owner,
                current_owner,
            },
        })
    }
}
