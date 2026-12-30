//! New directory trees have a complete immutable after-image before admission.
//! Native history/cache steps outside the selected directory retain their order.
use super::*;
use std::collections::BTreeSet;

pub(super) async fn complete(
    participant: &StorageParticipant,
    root: &str,
    plan: &mut PlannedAfs,
    limits: Limits,
) -> Result<(), AfsError> {
    let prefix = format!("{root}/");
    let mut files = BTreeMap::new();
    let mut directories = BTreeSet::new();
    let mut retained = Vec::new();
    let mut position = None;
    for change in std::mem::take(&mut plan.changes) {
        match change {
            StorageChange::MakeDirectory { path } if path == root => {
                if position.replace(retained.len()).is_some() {
                    return Err(RuleError::Duplicate.into());
                }
            }
            StorageChange::MakeDirectory { path } if path.starts_with(&prefix) => {
                directories.insert(path[prefix.len()..].to_owned());
            }
            StorageChange::Put {
                path,
                expected: None,
                content,
            } if path.starts_with(&prefix) => {
                if files
                    .insert(path[prefix.len()..].to_owned(), content)
                    .is_some()
                {
                    return Err(RuleError::Duplicate.into());
                }
            }
            change => retained.push(change),
        }
    }
    let position = position.ok_or(RuleError::InvalidState)?;
    let content = participant
        .stage_directory(files, directories, limits.max_entries, 8_388_608)
        .await?;
    retained.insert(
        position,
        StorageChange::PutTree {
            path: root.to_owned(),
            content,
        },
    );
    plan.changes = retained;
    Ok(())
}
