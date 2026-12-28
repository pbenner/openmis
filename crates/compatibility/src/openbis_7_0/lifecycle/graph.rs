use crate::openbis_7_0::{mutations::MutationError, records::RecordKind};
use std::collections::{BTreeMap, BTreeSet};

type Key = (RecordKind, i64);
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleNode {
    pub kind: RecordKind,
    pub key: i64,
    pub deletion: Option<i64>,
    pub original_deletion: Option<i64>,
    pub collection: Option<i64>,
    pub object: Option<i64>,
    pub container_object: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleSelection {
    pub roots: BTreeSet<Key>,
    pub members: BTreeSet<Key>,
}
pub struct DeletionGraph {
    nodes: BTreeMap<Key, LifecycleNode>,
    components: BTreeSet<(i64, i64)>,
}
impl DeletionGraph {
    /// Only live CONTAINER_COMPONENT edges belong here. Include every container
    /// of each candidate component, including containers outside the request.
    /// Relationship codes are resolved by the native adapter, never numeric IDs.
    pub fn new(
        nodes: Vec<LifecycleNode>,
        components: Vec<(i64, i64)>,
    ) -> Result<Self, MutationError> {
        if nodes.len() > 4096 || components.len() > 65536 {
            return Err(MutationError::Unsupported);
        }
        let count = nodes.len();
        let nodes: BTreeMap<_, _> = nodes.into_iter().map(|n| ((n.kind, n.key), n)).collect();
        if nodes.len() != count
            || nodes.values().any(|n| {
                n.key <= 0
                    || !matches!(
                        n.kind,
                        RecordKind::Collections | RecordKind::Objects | RecordKind::Datasets
                    )
            })
        {
            return Err(MutationError::Invalid);
        }
        let components: BTreeSet<_> = components.into_iter().collect();
        let mut indegree = BTreeMap::new();
        let mut children: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for &(parent, child) in &components {
            for key in [parent, child] {
                if nodes
                    .get(&(RecordKind::Datasets, key))
                    .is_none_or(|n| n.deletion.is_some())
                {
                    return Err(MutationError::Unsupported);
                }
                indegree.entry(key).or_insert(0_usize);
            }
            *indegree.get_mut(&child).unwrap() += 1;
            children.entry(parent).or_default().push(child);
        }
        let mut ready: Vec<_> = indegree
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut visited = 0;
        while let Some(parent) = ready.pop() {
            visited += 1;
            for child in children.get(&parent).into_iter().flatten() {
                let n = indegree.get_mut(child).unwrap();
                *n -= 1;
                if *n == 0 {
                    ready.push(*child);
                }
            }
        }
        if visited != indegree.len() {
            return Err(MutationError::Unsupported);
        }
        Ok(Self { nodes, components })
    }
    pub fn node(&self, key: Key) -> Option<&LifecycleNode> {
        self.nodes.get(&key)
    }
    pub fn restore(&self, deletion: i64) -> Result<LifecycleSelection, MutationError> {
        if deletion <= 0 {
            return Err(MutationError::Invalid);
        }
        let members: BTreeSet<_> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.deletion == Some(deletion))
            .map(|(k, _)| *k)
            .collect();
        if members.is_empty() {
            return Err(MutationError::NotFound);
        }
        Ok(LifecycleSelection {
            roots: self
                .nodes
                .iter()
                .filter(|(_, n)| n.original_deletion == Some(deletion))
                .map(|(key, _)| *key)
                .collect(),
            members,
        })
    }
    pub fn delete(&self, root: Key) -> Result<LifecycleSelection, MutationError> {
        let node = self.nodes.get(&root).ok_or(MutationError::NotFound)?;
        if node.deletion.is_some() {
            return Err(MutationError::Conflict);
        }
        let mut members = BTreeSet::from([root]);
        let mut collections = BTreeSet::new();
        let mut objects = BTreeSet::new();
        match root.0 {
            RecordKind::Collections => {
                collections.insert(root.1);
                objects.extend(
                    self.live(RecordKind::Objects)
                        .filter(|n| n.collection == Some(root.1))
                        .map(|n| n.key),
                );
            }
            RecordKind::Objects => {
                objects.insert(root.1);
                collections.extend(node.collection);
            }
            RecordKind::Datasets => {
                collections.extend(node.collection);
                objects.extend(node.object);
            }
            _ => return Err(MutationError::Unsupported),
        }
        if root.0 != RecordKind::Datasets {
            // TrashBO adds the directly contained samples once. Nested sample
            // containers are outside this verified profile and cannot be guessed.
            let components: BTreeSet<_> = self
                .live(RecordKind::Objects)
                .filter(|n| n.container_object.is_some_and(|id| objects.contains(&id)))
                .map(|n| n.key)
                .collect();
            if self.live(RecordKind::Objects).any(|n| {
                n.container_object
                    .is_some_and(|id| components.contains(&id))
            }) {
                return Err(MutationError::Unsupported);
            }
            objects.extend(components);
            members.extend(objects.iter().map(|id| (RecordKind::Objects, *id)));
        }
        let initial: BTreeSet<_> = if root.0 == RecordKind::Datasets {
            BTreeSet::from([root.1])
        } else {
            self.live(RecordKind::Datasets)
                .filter(|n| match root.0 {
                    RecordKind::Collections => n.collection == Some(root.1),
                    RecordKind::Objects => n.object.is_some_and(|id| objects.contains(&id)),
                    _ => false,
                })
                .map(|n| n.key)
                .collect()
        };
        // Native TrashBO checks each direct candidate's containers against the
        // selected owners. A sample owner takes precedence over its collection.
        for &(parent, child) in &self.components {
            if !initial.contains(&child) {
                continue;
            }
            let parent = &self.nodes[&(RecordKind::Datasets, parent)];
            let outside = if let Some(id) = parent.object {
                !objects.contains(&id)
            } else {
                parent
                    .collection
                    .is_some_and(|id| !collections.contains(&id))
            };
            if outside {
                return Err(MutationError::Conflict);
            }
        }
        // Native DataSetUtils selects descendants only when all their ancestor
        // containers are inside. Explicit roots ignore their own ancestor edges.
        let mut candidates = initial.clone();
        loop {
            let before = candidates.len();
            for &(parent, child) in &self.components {
                if candidates.contains(&parent) {
                    candidates.insert(child);
                }
            }
            if before == candidates.len() {
                break;
            }
        }
        loop {
            let removed: Vec<_> = self
                .components
                .iter()
                .filter(|(p, c)| {
                    candidates.contains(c)
                        && !(root.0 == RecordKind::Datasets && initial.contains(c))
                        && !candidates.contains(p)
                })
                .map(|(_, c)| *c)
                .collect();
            if removed.is_empty() {
                break;
            }
            for key in removed {
                candidates.remove(&key);
            }
        }
        for key in candidates {
            let n = &self.nodes[&(RecordKind::Datasets, key)];
            let selected = match root.0 {
                RecordKind::Collections => n.collection == Some(root.1),
                RecordKind::Objects => n.object.is_some_and(|id| objects.contains(&id)),
                RecordKind::Datasets => {
                    n.object.is_some_and(|id| objects.contains(&id))
                        || n.collection.is_some_and(|id| collections.contains(&id))
                }
                _ => false,
            };
            if selected || initial.contains(&key) {
                members.insert((RecordKind::Datasets, key));
            }
        }
        // The native consistency trigger refuses to leave a live owned dataset
        // beneath a deleted sample, including components in another collection.
        if root.0 != RecordKind::Datasets
            && self.live(RecordKind::Datasets).any(|n| {
                n.object.is_some_and(|id| objects.contains(&id))
                    && !members.contains(&(n.kind, n.key))
            })
        {
            return Err(MutationError::Conflict);
        }
        Ok(LifecycleSelection {
            roots: BTreeSet::from([root]),
            members,
        })
    }
    fn live(&self, kind: RecordKind) -> impl Iterator<Item = &LifecycleNode> {
        self.nodes
            .values()
            .filter(move |n| n.kind == kind && n.deletion.is_none())
    }
}
