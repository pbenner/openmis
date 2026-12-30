use super::*;
use crate::storage_participant::{StorageObserver, StoragePoint, filesystem::Roots};

/// A durable abort owns this exact tree. Partial cleanup can resume, but an
/// additional/replaced child is an integrity incident, never permission to erase.
pub(crate) fn discard(
    roots: &Roots,
    tree: &StorageTree,
    observer: Option<&dyn StorageObserver>,
    guard: &impl Fn() -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    let actual = super::super::ordered::capture(
        &roots.staging,
        tree.root(),
        16_384,
        8_388_608,
        u64::MAX,
        false,
    )?;
    for (path, version) in actual.entries() {
        if tree
            .entries()
            .get(path)
            .is_none_or(|expected| !expected.same_metadata(version))
        {
            return Err(StorageError::IntegrityIncident);
        }
    }
    for (path, version) in actual.entries().iter().rev() {
        guard()?;
        roots.staging.remove(path, version)?;
        if let Some(observer) = observer {
            observer.reached(StoragePoint::ArtifactRemoved)?;
        }
    }
    Ok(())
}
