//! Bounded, ordered native filesystem effects. Inputs must be a complete,
//! authorized inventory captured under a publication permit. A plan grants no
//! authority and performs no I/O: the coordinator must pin all observed versions,
//! reserve the affected trees, and persist the entire intent before publication.
mod history;
mod tree;
use super::{Area, CACHE, classify, validate_destination};
use openmis_domain::files::{Error, Kind, LogicalPath};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// An owner identity resolved by the native adapter, never a filesystem root.
    pub owner: String,
    pub path: LogicalPath,
}
impl Place {
    pub fn contains(&self, other: &Self) -> bool {
        self.owner == other.owner && self.path.contains(&other.path)
    }
    fn parent(&self) -> Result<Self, Error> {
        Ok(Self {
            owner: self.owner.clone(),
            path: self.path.parent().ok_or(Error::InvalidPath)?,
        })
    }
    fn join(&self, name: &str) -> Result<Self, Error> {
        Ok(Self {
            owner: self.owner.clone(),
            path: self.path.join(name)?,
        })
    }
    fn at(&self, path: LogicalPath) -> Self {
        Self {
            owner: self.owner.clone(),
            path,
        }
    }
    fn validate(&self) -> Result<(), Error> {
        if self.owner.is_empty()
            || self.owner.len() > 512
            || self.owner.chars().any(char::is_control)
        {
            return Err(Error::InvalidOwner);
        }
        if self.path.as_str().split('/').count() > 65
            || self.path.as_str().split('/').any(|p| p.len() > 255)
        {
            return Err(Error::InvalidPath);
        }
        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct Observation<V> {
    pub kind: Kind,
    pub version: V,
    /// The observed native instant; directory timestamps can be unavailable.
    /// Collision names require it and the injected native timezone formatter.
    pub modified_unix_millis: Option<i64>,
}
pub type Inventory<V> = BTreeMap<Place, Observation<V>>;
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_entries: usize,
    pub max_steps: usize,
}
#[derive(Debug, Clone)]
pub enum Command {
    CreateDirectory { target: Place },
    CreateFile { target: Place },
    Replace { source: Place },
    Move { source: Place, target: Place },
    Copy { source: Place, target: Place },
    Trash { source: Place },
    Restore { source: Place, target: Place },
    Purge { source: Place },
    Snapshot { source: Place, at_unix_millis: i64 },
}
#[derive(Debug, Clone)]
pub enum Step<V> {
    /// Already verified bytes supplied by the transfer worker; no overwrite.
    CreateFile {
        target: Place,
    },
    MakeDirectory {
        target: Place,
    },
    Copy {
        source: Place,
        target: Place,
        expected: V,
    },
    Move {
        source: Place,
        target: Place,
        expected: V,
    },
    Remove {
        target: Place,
        expected: V,
        empty_only: bool,
    },
    /// The caller supplies already staged, verified replacement bytes.
    Replace {
        target: Place,
        expected: V,
    },
}
#[derive(Debug)]
pub struct Plan<V> {
    steps: Vec<Step<V>>,
}
impl<V: Clone> Plan<V> {
    /// `local_time` must format the configured native timezone, not the process
    /// timezone. Native names use yyyy_MM_dd_HH_mm_ss_SSS and convey no author.
    pub fn build(
        inventory: Inventory<V>,
        command: Command,
        limits: Limits,
        local_time: impl Fn(i64) -> Result<String, Error>,
    ) -> Result<Self, Error> {
        Self::build_many(inventory, std::iter::once(command), limits, local_time)
    }
    /// A named OpenMIS snapshot group captures several native files in one
    /// bounded plan. Shared history directories and collisions are planned once.
    pub fn build_many(
        inventory: Inventory<V>,
        commands: impl IntoIterator<Item = Command>,
        limits: Limits,
        local_time: impl Fn(i64) -> Result<String, Error>,
    ) -> Result<Self, Error> {
        let mut builder = Builder::new(inventory, limits, local_time)?;
        for (index, command) in commands.into_iter().enumerate() {
            if index >= limits.max_steps {
                return Err(Error::Capacity);
            }
            builder.command(command)?;
        }
        Ok(Self {
            steps: builder.steps,
        })
    }
    pub fn steps(&self) -> &[Step<V>] {
        &self.steps
    }
    pub fn into_steps(self) -> Vec<Step<V>> {
        self.steps
    }
}
#[derive(Clone)]
struct Node<V> {
    kind: Kind,
    version: Option<V>,
    modified_unix_millis: Option<i64>,
}
struct Builder<V, F> {
    tree: BTreeMap<Place, Node<V>>,
    steps: Vec<Step<V>>,
    limits: Limits,
    local_time: F,
}
impl<V: Clone, F: Fn(i64) -> Result<String, Error>> Builder<V, F> {
    fn new(inventory: Inventory<V>, limits: Limits, local_time: F) -> Result<Self, Error> {
        if !(1..=16_384).contains(&limits.max_entries)
            || !(1..=256).contains(&limits.max_steps)
            || inventory.len() > limits.max_entries
        {
            return Err(Error::Capacity);
        }
        for (place, row) in &inventory {
            place.validate()?;
            if place.path.is_root() {
                if row.kind != Kind::Directory {
                    return Err(Error::NotDirectory);
                }
            } else if inventory
                .get(&place.parent()?)
                .is_none_or(|n| n.kind != Kind::Directory)
            {
                return Err(Error::Unavailable);
            }
        }
        Ok(Self {
            tree: inventory
                .into_iter()
                .map(|(p, n)| {
                    (
                        p,
                        Node {
                            kind: n.kind,
                            version: Some(n.version),
                            modified_unix_millis: n.modified_unix_millis,
                        },
                    )
                })
                .collect(),
            steps: Vec::new(),
            limits,
            local_time,
        })
    }
    fn command(&mut self, command: Command) -> Result<(), Error> {
        match command {
            Command::CreateFile { target } => {
                target.validate()?;
                validate_destination(&target.path)?;
                if self.tree.contains_key(&target) {
                    return Err(Error::AlreadyExists);
                }
                self.ensure_directory(&target.parent()?)?;
                if self.tree.len() >= self.limits.max_entries {
                    return Err(Error::Capacity);
                }
                self.push(Step::CreateFile {
                    target: target.clone(),
                })?;
                self.tree.insert(
                    target.clone(),
                    Node {
                        kind: Kind::File,
                        version: None,
                        modified_unix_millis: None,
                    },
                );
                self.clear_caches(&target)?;
            }
            Command::CreateDirectory { target } => {
                self.destination(&target)?;
                self.mkdir(&target)?;
            }
            Command::Replace { source } => {
                self.source(&source, false)?;
                validate_destination(&source.path)?;
                let expected = self.file(&source)?;
                self.push(Step::Replace {
                    target: source.clone(),
                    expected,
                })?;
                self.clear_caches(&source)?;
            }
            Command::Move { source, target } => {
                self.source(&source, false)?;
                self.destination(&target)?;
                if source.contains(&target) {
                    return Err(Error::Cycle);
                }
                self.move_with_history(&source, &target)?;
            }
            Command::Restore { source, target } => {
                self.source(&source, true)?;
                if classify(&source.path)? != Area::Trash {
                    return Err(Error::InvalidState);
                }
                self.destination(&target)?;
                if source.contains(&target) {
                    return Err(Error::Cycle);
                }
                self.move_with_history(&source, &target)?;
            }
            Command::Copy { source, target } => {
                self.source(&source, false)?;
                self.destination(&target)?;
                if source.contains(&target) {
                    return Err(Error::Cycle);
                }
                self.copy_tree(&source, &target)?;
                self.clear_caches(&target)?;
            }
            Command::Trash { source } => {
                self.source(&source, false)?;
                self.trash(&source)?;
            }
            Command::Purge { source } => {
                self.source(&source, true)?;
                self.remove(&source, false)?;
                self.clear_caches(&source)?;
                self.clear_snapshots(&source)?;
            }
            Command::Snapshot {
                source,
                at_unix_millis,
            } => {
                self.source(&source, false)?;
                validate_destination(&source.path)?;
                self.file(&source)?;
                let base = self
                    .snapshot_place(&source)?
                    .join(&self.time(at_unix_millis)?)?;
                let target = self.unique(&base)?;
                self.ensure_directory(&target.parent()?)?;
                self.copy_file(&source, &target)?;
            }
        }
        Ok(())
    }
    fn source(&self, source: &Place, allow_trash: bool) -> Result<(), Error> {
        source.validate()?;
        if source.path.is_root() {
            return Err(Error::InvalidPath);
        }
        match classify(&source.path)? {
            Area::Active => {}
            Area::Trash if allow_trash => {}
            Area::Snapshot { .. } => return Err(Error::Immutable),
            _ => return Err(Error::InvalidState),
        }
        self.node(source)?;
        Ok(())
    }
    fn destination(&self, target: &Place) -> Result<(), Error> {
        target.validate()?;
        validate_destination(&target.path)?;
        if self.tree.contains_key(target) {
            return Err(Error::AlreadyExists);
        }
        if self.node(&target.parent()?)?.kind != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        Ok(())
    }
    fn node(&self, path: &Place) -> Result<&Node<V>, Error> {
        self.tree.get(path).ok_or(Error::Unavailable)
    }
    fn version(&self, path: &Place) -> Result<V, Error> {
        self.node(path)?.version.clone().ok_or(Error::Unsupported)
    }
    fn file(&self, path: &Place) -> Result<V, Error> {
        if self.node(path)?.kind != Kind::File {
            return Err(Error::NotFile);
        }
        self.version(path)
    }
    fn push(&mut self, step: Step<V>) -> Result<(), Error> {
        if self.steps.len() >= self.limits.max_steps {
            return Err(Error::Capacity);
        }
        self.steps.push(step);
        Ok(())
    }
    fn time(&self, millis: i64) -> Result<String, Error> {
        let text = (self.local_time)(millis)?;
        if text.len() != 23
            || chrono::NaiveDateTime::parse_from_str(&text, "%Y_%m_%d_%H_%M_%S_%3f").is_err()
        {
            return Err(Error::InvalidVersion);
        }
        Ok(text)
    }
}
