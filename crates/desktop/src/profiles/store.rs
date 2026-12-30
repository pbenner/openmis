//! Bounded non-secret preferences; persistence never depends on the launch cwd.
use super::{Directories, Profile};
use crate::Error;
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};

const MAX_PROFILES: usize = 64;
const MAX_PREFERENCES_BYTES: u64 = 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub instance_id: String,
    pub profiles: Vec<Profile>,
    pub selected: Option<String>,
}
pub struct ProfileStore {
    path: PathBuf,
    preferences: Preferences,
    _lock: fs::File,
}
impl ProfileStore {
    pub fn open(directories: &Directories) -> Result<Self, Error> {
        for root in [directories.preferences(), directories.cache()] {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)
                .map_err(|_| Error::Configuration)?;
            if !fs::symlink_metadata(root)
                .map_err(|_| Error::Configuration)?
                .is_dir()
            {
                return Err(Error::Configuration);
            }
        }
        let resolved_preferences = directories
            .preferences()
            .canonicalize()
            .map_err(|_| Error::Configuration)?;
        let resolved_cache = directories
            .cache()
            .canonicalize()
            .map_err(|_| Error::Configuration)?;
        if resolved_preferences.starts_with(&resolved_cache)
            || resolved_cache.starts_with(&resolved_preferences)
        {
            return Err(Error::Configuration);
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(directories.preferences().join("instance.lock"))
            .map_err(|_| Error::Configuration)?;
        if !lock.metadata().map_err(|_| Error::Configuration)?.is_file() {
            return Err(Error::Configuration);
        }
        lock.try_lock().map_err(|_| Error::Configuration)?;
        let path = directories.preferences().join("profiles.json");
        let existing = fs::OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(&path);
        let preferences = match existing {
            Ok(file) => {
                let info = file.metadata().map_err(|_| Error::Configuration)?;
                if !info.is_file() || info.len() > MAX_PREFERENCES_BYTES {
                    return Err(Error::Configuration);
                }
                let mut bytes = Vec::new();
                file.take(MAX_PREFERENCES_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| Error::Configuration)?;
                if bytes.len() as u64 > MAX_PREFERENCES_BYTES {
                    return Err(Error::Configuration);
                }
                serde_json::from_slice(&bytes).map_err(|_| Error::Configuration)?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Preferences {
                instance_id: uuid::Uuid::new_v4().to_string(),
                profiles: vec![],
                selected: None,
            },
            Err(_) => return Err(Error::Configuration),
        };
        validate(&preferences)?;
        let store = Self {
            path,
            preferences,
            _lock: lock,
        };
        store.persist(&store.preferences)?;
        Ok(store)
    }
    pub fn snapshot(&self) -> Preferences {
        self.preferences.clone()
    }
    pub fn save(&mut self, profile: Profile) -> Result<(), Error> {
        let mut next = self.preferences.clone();
        if let Some(old) = next.profiles.iter_mut().find(|p| p.id() == profile.id()) {
            *old = profile;
        } else {
            next.profiles.push(profile);
        }
        self.commit(next)
    }
    pub fn select(&mut self, id: &str) -> Result<Profile, Error> {
        let profile = self
            .preferences
            .profiles
            .iter()
            .find(|p| p.id() == id)
            .ok_or(Error::Configuration)?
            .clone();
        let mut next = self.preferences.clone();
        next.selected = Some(id.into());
        self.commit(next)?;
        Ok(profile)
    }
    fn commit(&mut self, next: Preferences) -> Result<(), Error> {
        validate(&next)?;
        self.persist(&next)?;
        self.preferences = next;
        Ok(())
    }
    fn persist(&self, value: &Preferences) -> Result<(), Error> {
        let parent = self.path.parent().ok_or(Error::Configuration)?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Configuration)?;
        let bytes = serde_json::to_vec(value).map_err(|_| Error::Configuration)?;
        if bytes.len() as u64 > MAX_PREFERENCES_BYTES {
            return Err(Error::Capacity);
        }
        temporary
            .write_all(&bytes)
            .map_err(|_| Error::Configuration)?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|_| Error::Configuration)?;
        temporary
            .persist(&self.path)
            .map_err(|_| Error::Configuration)?;
        fs::File::open(parent)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Configuration)
    }
}
fn validate(p: &Preferences) -> Result<(), Error> {
    if !super::identifier(&p.instance_id) || p.profiles.len() > MAX_PROFILES {
        return Err(Error::Configuration);
    }
    let mut ids = std::collections::BTreeSet::new();
    if p.profiles.iter().any(|p| !ids.insert(p.id()))
        || p.selected
            .as_ref()
            .is_some_and(|id| !ids.contains(id.as_str()))
    {
        return Err(Error::Configuration);
    }
    Ok(())
}
