use super::*;
use crate::storage_participant::{
    StorageSettings,
    filesystem::Roots,
    manifest::{Change, Kind},
};
use std::collections::BTreeSet;

pub(super) fn build(
    roots: &Roots,
    settings: &StorageSettings,
    trees: Vec<StorageTree>,
    input: Vec<StorageChange>,
    mut directory_ids: Vec<String>,
) -> Result<Manifest, StorageError> {
    if input.is_empty() {
        return Ok(Manifest {
            format: "openmis.storage-intent/2".into(),
            binding: roots.binding(&settings.resource, &settings.installation),
            changes: Vec::new(),
            ordered: Some(TreeIntent {
                before: trees.clone(),
                after: trees,
            }),
            staged_trees: Vec::new(),
        });
    }
    directory_ids.reverse();
    let mut image: BTreeMap<_, _> = trees.iter().flat_map(|t| t.entries.clone()).collect();
    let mut changes = Vec::new();
    let mut artifacts = BTreeSet::new();
    let mut staged_trees = Vec::new();
    let mut inserted_roots: Vec<String> = Vec::new();
    let mut directory_times: BTreeMap<_, _> = trees
        .iter()
        .flat_map(|t| t.directory_modified_millis.clone())
        .collect();
    for item in input {
        let mut inserted_tree = None;
        let change = match item {
            StorageChange::PutTree { path, content } => {
                super::verify(&roots.staging, std::slice::from_ref(&content.tree), false)?;
                inserted_tree = Some(content.tree.relocated(&path)?);
                staged_trees.push(content.tree);
                Change::Put {
                    path,
                    before: None,
                    after: content.artifact.version.clone(),
                    artifact: content.artifact,
                }
            }
            StorageChange::Put {
                path,
                expected,
                content,
            } => {
                if content.0.version.kind != Kind::File
                    || expected.as_ref().is_some_and(|v| v.kind != Kind::File)
                {
                    return Err(StorageError::Invalid);
                }
                let mut after = content.0.version.clone();
                if let Some(old) = &expected {
                    after.uid = old.uid;
                    after.gid = old.gid;
                    after.mode = old.mode;
                }
                if after.uid != settings.owner_uid {
                    return Err(StorageError::UnsupportedLayout);
                }
                Change::Put {
                    path,
                    before: expected,
                    artifact: content.0,
                    after,
                }
            }
            StorageChange::MakeDirectory { path } => {
                let artifact = roots.stage_directory(
                    &directory_ids.pop().ok_or(StorageError::Invalid)?,
                    settings,
                )?;
                Change::Put {
                    path,
                    before: None,
                    after: artifact.version.clone(),
                    artifact,
                }
            }
            StorageChange::Move {
                source,
                target,
                expected,
            } => Change::Move {
                source,
                target,
                before: expected,
            },
            StorageChange::Remove { path, expected } => Change::Remove {
                path,
                before: expected,
                empty_only: false,
            },
            StorageChange::RemoveEmptyDirectory { path, expected } => Change::Remove {
                path,
                before: expected,
                empty_only: true,
            },
        };
        let paths = match &change {
            Change::Put { path, .. } | Change::Remove { path, .. } => vec![path],
            Change::Move { source, target, .. } => vec![source, target],
        };
        for path in paths {
            manifest::path(path)?;
            // Inserting/removing a child changes only its immediate parent's
            // timestamp. Unchanged and renamed subtrees retain their times.
            if let Some((parent, _)) = path.rsplit_once('/') {
                directory_times.remove(parent);
            }
            // A whole-tree publication preserves captured index timestamps and
            // is not a scratch directory for later overlapping effects.
            if inserted_roots
                .iter()
                .any(|root| contains(root, path) || contains(path, root))
            {
                return Err(StorageError::Invalid);
            }
            let selected = trees
                .iter()
                .find(|t| contains(&t.root, path))
                .ok_or(StorageError::UnsafePath)?;
            if selected.root == *path {
                // Root creation is the only allowed root effect. Ancestors are
                // pinned outside the complete selected tree, never fabricated.
                if !selected.entries.is_empty()
                    || !matches!(&change, Change::Put { before: None, after, .. } if after.kind == Kind::Directory)
                {
                    return Err(StorageError::UnsafePath);
                }
            } else {
                let parent = path.rsplit_once('/').ok_or(StorageError::Invalid)?.0;
                if image.get(parent).is_none_or(|v| v.kind != Kind::Directory) {
                    return Err(StorageError::Conflict);
                }
            }
        }
        match &change {
            Change::Put {
                path,
                before,
                artifact,
                after,
            } => {
                if image.get(path) != before.as_ref() {
                    return Err(StorageError::Conflict);
                }
                if !artifacts.insert(artifact.id.clone()) {
                    return Err(StorageError::Invalid);
                }
                roots.staging.require(
                    &artifact.id,
                    &artifact.version,
                    false,
                    settings.max_file_bytes,
                )?;
                image.insert(path.clone(), after.clone());
            }
            Change::Move {
                source,
                target,
                before,
            } => {
                if image.get(source) != Some(before)
                    || image.contains_key(target)
                    || contains(source, target)
                {
                    return Err(StorageError::Conflict);
                }
                let selected: Vec<_> = image
                    .keys()
                    .filter(|p| contains(source, p))
                    .cloned()
                    .collect();
                for path in selected {
                    let moved = manifest::path(&format!("{target}{}", &path[source.len()..]))?;
                    let row = image.remove(&path).ok_or(StorageError::Invalid)?;
                    if let Some(time) = directory_times.remove(&path) {
                        directory_times.insert(moved.clone(), time);
                    }
                    if image.insert(moved, row).is_some() {
                        return Err(StorageError::Conflict);
                    }
                }
            }
            Change::Remove {
                path,
                before,
                empty_only,
            } => {
                if image.get(path) != Some(before) {
                    return Err(StorageError::Conflict);
                }
                let selected: Vec<_> = image
                    .keys()
                    .filter(|p| contains(path, p))
                    .cloned()
                    .collect();
                if *empty_only && (before.kind != Kind::Directory || selected.len() != 1) {
                    return Err(StorageError::Conflict);
                }
                for selected in selected {
                    image.remove(&selected);
                    directory_times.remove(&selected);
                }
            }
        }
        if let Some(tree) = inserted_tree {
            for (path, version) in tree.entries {
                if path != tree.root && image.insert(path, version).is_some() {
                    return Err(StorageError::Conflict);
                }
            }
            directory_times.extend(tree.directory_modified_millis);
            inserted_roots.push(tree.root);
        }
        changes.push(change);
    }
    let mut after = Vec::new();
    for tree in &trees {
        let entries: BTreeMap<_, _> = image
            .iter()
            .filter(|(p, _)| contains(&tree.root, p))
            .map(|(p, v)| (p.clone(), v.clone()))
            .collect();
        let bytes = entries
            .keys()
            .chain(tree.ancestors.keys())
            .map(|p| p.len() + 256)
            .sum::<usize>();
        if entries.len() > tree.max_entries || bytes > tree.max_bytes {
            return Err(StorageError::Capacity);
        }
        let projected = StorageTree {
            root: tree.root.clone(),
            entries,
            ancestors: tree.ancestors.clone(),
            // Child effects legitimately change directory times; keep final
            // identity checks, while the before image pins collision naming.
            directory_modified_millis: directory_times
                .iter()
                .filter(|(p, _)| contains(&tree.root, p))
                .map(|(p, t)| (p.clone(), *t))
                .collect(),
            max_entries: tree.max_entries,
            max_bytes: tree.max_bytes,
        };
        // Final verification captures directory timestamps even though their
        // values cannot be predicted before the changes run. Reserve enough
        // encoded space at admission, before a commit can become durable.
        let mut bounded = projected.clone();
        bounded.directory_modified_millis = bounded
            .entries
            .iter()
            .filter(|(_, version)| version.kind == Kind::Directory)
            .map(|(path, _)| (path.clone(), i64::MIN))
            .collect();
        if serde_json::to_vec(&bounded)
            .map_err(|_| StorageError::Invalid)?
            .len()
            > tree.max_bytes
        {
            return Err(StorageError::Capacity);
        }
        after.push(projected);
    }
    Ok(Manifest {
        format: if staged_trees.is_empty() {
            "openmis.storage-intent/2"
        } else {
            "openmis.storage-intent/3"
        }
        .into(),
        binding: roots.binding(&settings.resource, &settings.installation),
        changes,
        ordered: Some(TreeIntent {
            before: trees,
            after,
        }),
        staged_trees,
    })
}
