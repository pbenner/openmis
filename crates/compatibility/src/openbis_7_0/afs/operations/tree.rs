use super::*;

impl<V: Clone, F: Fn(i64) -> Result<String, Error>> Builder<V, F> {
    pub(super) fn mkdir(&mut self, target: &Place) -> Result<(), Error> {
        target.validate()?;
        if self.tree.contains_key(target) {
            return Err(Error::AlreadyExists);
        }
        if self.node(&target.parent()?)?.kind != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        if self.tree.len() >= self.limits.max_entries {
            return Err(Error::Capacity);
        }
        self.push(Step::MakeDirectory {
            target: target.clone(),
        })?;
        self.tree.insert(
            target.clone(),
            Node {
                kind: Kind::Directory,
                version: None,
                modified_unix_millis: None,
            },
        );
        Ok(())
    }
    pub(super) fn ensure_directory(&mut self, target: &Place) -> Result<(), Error> {
        if let Some(node) = self.tree.get(target) {
            return if node.kind == Kind::Directory {
                Ok(())
            } else {
                Err(Error::NotDirectory)
            };
        }
        self.ensure_directory(&target.parent()?)?;
        self.mkdir(target)
    }
    pub(super) fn selected(&self, root: &Place) -> Vec<Place> {
        self.tree
            .keys()
            .filter(|p| root.contains(p))
            .cloned()
            .collect()
    }
    fn remap(source: &Place, target: &Place, child: &Place) -> Result<Place, Error> {
        let suffix = child
            .path
            .as_str()
            .strip_prefix(source.path.as_str())
            .ok_or(Error::InvalidPath)?;
        let result = target.at(LogicalPath::parse(&format!(
            "{}{suffix}",
            target.path.as_str()
        ))?);
        result.validate()?;
        Ok(result)
    }
    pub(super) fn move_tree(&mut self, source: &Place, target: &Place) -> Result<(), Error> {
        target.validate()?;
        if source.contains(target) {
            return Err(Error::Cycle);
        }
        if self.tree.contains_key(target) {
            return Err(Error::AlreadyExists);
        }
        self.ensure_directory(&target.parent()?)?;
        let expected = self.version(source)?;
        let paths = self.selected(source);
        self.push(Step::Move {
            source: source.clone(),
            target: target.clone(),
            expected,
        })?;
        for path in paths {
            let destination = Self::remap(source, target, &path)?;
            let row = self.tree.remove(&path).ok_or(Error::Unavailable)?;
            if self.tree.insert(destination, row).is_some() {
                return Err(Error::AlreadyExists);
            }
        }
        Ok(())
    }
    pub(super) fn copy_file(&mut self, source: &Place, target: &Place) -> Result<(), Error> {
        target.validate()?;
        if self.tree.contains_key(target) {
            return Err(Error::AlreadyExists);
        }
        if self.tree.len() >= self.limits.max_entries {
            return Err(Error::Capacity);
        }
        let expected = self.file(source)?;
        if self.node(&target.parent()?)?.kind != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        self.push(Step::Copy {
            source: source.clone(),
            target: target.clone(),
            expected,
        })?;
        self.tree.insert(
            target.clone(),
            Node {
                kind: Kind::File,
                version: None,
                modified_unix_millis: None,
            },
        );
        Ok(())
    }
    pub(super) fn copy_tree(&mut self, source: &Place, target: &Place) -> Result<(), Error> {
        for path in self.selected(source) {
            let destination = Self::remap(source, target, &path)?;
            match self.node(&path)?.kind {
                Kind::Directory => self.mkdir(&destination)?,
                Kind::File => self.copy_file(&path, &destination)?,
            }
        }
        Ok(())
    }
    pub(super) fn remove(&mut self, target: &Place, empty_only: bool) -> Result<(), Error> {
        let selected = self.selected(target);
        if empty_only && (selected.len() != 1 || self.node(target)?.kind != Kind::Directory) {
            return Err(Error::InvalidState);
        }
        let expected = self.version(target)?;
        self.push(Step::Remove {
            target: target.clone(),
            expected,
            empty_only,
        })?;
        for path in selected {
            self.tree.remove(&path);
        }
        Ok(())
    }
    pub(super) fn unique(&self, base: &Place) -> Result<Place, Error> {
        let mut selected = base.clone();
        for suffix in 2..=self.limits.max_entries + 2 {
            selected.validate()?;
            if !self.tree.contains_key(&selected) {
                return Ok(selected);
            }
            selected = base.parent()?.join(&format!(
                "{}_{suffix}",
                base.path.name().ok_or(Error::InvalidPath)?
            ))?;
        }
        Err(Error::Capacity)
    }
}
