use super::*;
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use openmis_coordination::{file_identities::FileObservation, publication::RecordPermit};
use openmis_domain::files::LogicalPath;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowseCursor {
    pub revision: String,
    pub last_path: String,
}
pub struct AfsBrowse {
    pub parent_id: Option<String>,
    pub trashed: bool,
    pub after: Option<BrowseCursor>,
    pub limit: u32,
}
pub struct ObservedPage {
    pub entries: Vec<ResolvedEntry>,
    pub parent_id: Option<String>,
    pub next: Option<BrowseCursor>,
}
impl AfsReadServices {
    pub async fn browse(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
        browse: AfsBrowse,
    ) -> Result<(ObservedFiles, ObservedPage), StorageError> {
        if !(1..=256).contains(&browse.limit) {
            return Err(StorageError::InvalidPath);
        }
        let result = self
            .read(actor, now, owner, Selection::Browse(browse), false)
            .await?;
        Ok((result.view, result.page.ok_or(StorageError::Unavailable)?))
    }
    pub(super) async fn browse_in(
        &self,
        permit: &RecordPermit,
        view: &ObservedFiles,
        browse: AfsBrowse,
    ) -> Result<ObservedPage, StorageError> {
        if browse
            .after
            .as_ref()
            .is_some_and(|c| c.revision != view.revision)
        {
            return Err(StorageError::StaleCursor);
        }
        let owner = OwnerRef {
            kind: match view.owner.owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(StorageError::Unsupported),
            }
            .into(),
            id: view.owner.owner.id.clone(),
        };
        let area = if browse.trashed {
            Area::Trash
        } else {
            Area::Active
        };
        let parent = if let Some(id) = &browse.parent_id {
            let binding = self
                .control
                .file_binding(id)
                .await
                .map_err(entries::control_error)?
                .ok_or(StorageError::NotFound)?;
            if binding.owner != owner {
                return Err(StorageError::NotFound);
            }
            let entry = self.resolve_in(permit, view, binding).await?;
            let path = LogicalPath::parse(&entry.binding.logical_path)
                .map_err(|_| StorageError::Unavailable)?;
            if !entry.version.is_directory()
                || classify(&path).map_err(|_| StorageError::Unavailable)? != area
            {
                return Err(StorageError::NotFound);
            }
            path
        } else {
            if browse.trashed {
                openmis_compatibility::openbis_7_0::afs::trash_root()
            } else {
                LogicalPath::parse("/")
            }
            .map_err(|_| StorageError::Unavailable)?
        };
        let Some(tree) = &view.tree else {
            return Ok(ObservedPage {
                entries: vec![],
                parent_id: browse.parent_id,
                next: None,
            });
        };
        let location = view
            .owner
            .location
            .as_ref()
            .ok_or(StorageError::Unavailable)?;
        let mut paths = Vec::new();
        for physical in tree.entries().keys() {
            let relative = physical
                .strip_prefix(tree.root())
                .ok_or(StorageError::Unavailable)?;
            if relative.is_empty() {
                continue;
            }
            let path = LogicalPath::parse(relative).map_err(|_| StorageError::Unavailable)?;
            if path.parent().as_ref() != Some(&parent)
                || classify(&path).map_err(|_| StorageError::Unavailable)? != area
                || browse
                    .after
                    .as_ref()
                    .is_some_and(|c| path.as_str() <= c.last_path.as_str())
            {
                continue;
            }
            paths.push(path);
            if paths.len() > browse.limit as usize {
                break;
            }
        }
        let more = paths.len() > browse.limit as usize;
        paths.truncate(browse.limit as usize);
        let mut observations = Vec::new();
        for path in &paths {
            observations.push(FileObservation {
                owner: owner.clone(),
                resource: location.resource.clone(),
                logical_path: path.as_str().into(),
                object: self
                    .files
                    .object_identity(permit, location, tree, path)
                    .await?,
            });
        }
        let bindings = self
            .publication
            .observe_file_identities(permit, observations)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        let mut entries = Vec::new();
        for binding in bindings {
            entries.push(self.resolve_in(permit, view, binding).await?);
        }
        let next = if more {
            Some(BrowseCursor {
                revision: view.revision.clone(),
                last_path: paths
                    .last()
                    .ok_or(StorageError::Unavailable)?
                    .as_str()
                    .into(),
            })
        } else {
            None
        };
        Ok(ObservedPage {
            entries,
            parent_id: browse.parent_id,
            next,
        })
    }
}
