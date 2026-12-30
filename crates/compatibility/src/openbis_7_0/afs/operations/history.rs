use super::*;

impl<V: Clone, F: Fn(i64) -> Result<String, Error>> Builder<V, F> {
    fn caches(source: &Place) -> Result<[Place; 2], Error> {
        let parent = source.parent()?.join(CACHE)?;
        let name = source.path.name().ok_or(Error::InvalidPath)?;
        Ok([
            parent.join(&format!("{name}-hash.md5"))?,
            parent.join(&format!("{name}-preview.jpg"))?,
        ])
    }
    pub(super) fn clear_caches(&mut self, source: &Place) -> Result<(), Error> {
        for path in Self::caches(source)? {
            if self.tree.contains_key(&path) {
                self.remove(&path, false)?;
            }
        }
        Ok(())
    }
    pub(super) fn snapshot_place(&self, source: &Place) -> Result<Place, Error> {
        Ok(source.at(super::super::snapshot_directory(&source.path)?))
    }
    fn prune_snapshot_parent(&mut self, snapshots: &Place) -> Result<(), Error> {
        let parent = snapshots.parent()?;
        if self.tree.contains_key(&parent) && self.selected(&parent).len() == 1 {
            self.remove(&parent, true)?;
        }
        Ok(())
    }
    pub(super) fn clear_snapshots(&mut self, source: &Place) -> Result<(), Error> {
        let snapshots = self.snapshot_place(source)?;
        if self.tree.contains_key(&snapshots) {
            self.remove(&snapshots, false)?;
        }
        self.prune_snapshot_parent(&snapshots)
    }
    pub(super) fn move_with_history(
        &mut self,
        source: &Place,
        target: &Place,
    ) -> Result<(), Error> {
        self.move_tree(source, target)?;
        self.clear_caches(target)?;
        for (old, new) in Self::caches(source)?.into_iter().zip(Self::caches(target)?) {
            if self.tree.contains_key(&old) {
                self.ensure_directory(&new.parent()?)?;
                self.copy_file(&old, &new)?;
                self.remove(&old, false)?;
            }
        }
        let old = self.snapshot_place(source)?;
        let new = self.snapshot_place(target)?;
        if self.tree.contains_key(&old) {
            if self.tree.contains_key(&new) {
                if self.node(&new)?.kind != Kind::Directory {
                    return Err(Error::NotDirectory);
                }
                let children: Vec<_> = self
                    .tree
                    .keys()
                    .filter(|p| p.parent().ok().as_ref() == Some(&old))
                    .cloned()
                    .collect();
                for child in children {
                    let destination =
                        self.unique(&new.join(child.path.name().ok_or(Error::InvalidPath)?)?)?;
                    self.move_tree(&child, &destination)?;
                }
                self.remove(&old, true)?;
            } else {
                self.move_tree(&old, &new)?;
            }
        }
        self.prune_snapshot_parent(&old)
    }
    pub(super) fn trash(&mut self, source: &Place) -> Result<(), Error> {
        let target = source.at(super::super::trash_path(&source.path)?);
        if self.tree.contains_key(&target) {
            if self.node(source)?.kind == Kind::Directory
                && self.node(&target)?.kind == Kind::Directory
            {
                // Native enumerates regular files first; moving each one also
                // removes its sibling snapshot/cached entries before recursion.
                for kind in [Kind::File, Kind::Directory] {
                    let children: Vec<_> = self
                        .tree
                        .iter()
                        .filter(|(p, n)| n.kind == kind && p.parent().ok().as_ref() == Some(source))
                        .map(|(p, _)| p.clone())
                        .collect();
                    for child in children {
                        if self.tree.contains_key(&child) {
                            self.trash(&child)?;
                        }
                    }
                }
                return self.remove(source, true);
            }
            let instant = self
                .node(&target)?
                .modified_unix_millis
                .ok_or(Error::Unavailable)?;
            let alternate = target.parent()?.join(&format!(
                "{}#{}",
                target.path.name().ok_or(Error::InvalidPath)?,
                self.time(instant)?
            ))?;
            let alternate = self.unique(&alternate)?;
            self.move_with_history(&target, &alternate)?;
        }
        self.move_with_history(source, &target)
    }
}
