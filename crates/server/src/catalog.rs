//! Trusted local product artifacts, read through explicit anchored resources.
//! This loader is never an upload or an approval route for candidate bundles.
use openmis_domain::{
    catalog::{CatalogCompatibility, CatalogError, CatalogManifest, CatalogRelease},
    metadata::bundle::ModelBundle,
};
use rustix::fs::{Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogMode {
    Production,
    Fixture,
}
pub struct LoadedRelease {
    release: CatalogRelease,
    bundle: ModelBundle,
    document: String,
}
impl LoadedRelease {
    pub fn release(&self) -> &CatalogRelease {
        &self.release
    }
    pub fn bundle(&self) -> &ModelBundle {
        &self.bundle
    }
    pub fn document(&self) -> &str {
        &self.document
    }
    pub fn compatibility(&self) -> CatalogCompatibility {
        CatalogCompatibility::NotAssessed
    }
}

/// Bounded, regular, non-symlink product resource. Also used by distribution tooling.
/// The configured root is trusted; resource names must stay below it.
pub fn read_artifact(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>, CatalogError> {
    let name = Path::new(name);
    if limit == 0
        || limit > 64 * 1024 * 1024
        || !root.is_absolute()
        || name.as_os_str().is_empty()
        || name.is_absolute()
        || name.components().count() > 64
        || !name.components().all(|c| matches!(c, Component::Normal(_)))
        || name.as_os_str().as_encoded_bytes().contains(&b'\\')
    {
        return Err(CatalogError::Invalid);
    }
    let mut directory = open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| CatalogError::Unavailable)?;
    let mut components = name.components().peekable();
    while let Some(component) = components.next() {
        let last = components.peek().is_none();
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if !last {
            flags |= OFlags::DIRECTORY;
        }
        let child = openat(&directory, component.as_os_str(), flags, Mode::empty())
            .map_err(|_| CatalogError::Unavailable)?;
        if last {
            let file = File::from(child);
            let metadata = file.metadata().map_err(|_| CatalogError::Unavailable)?;
            if !metadata.is_file() || metadata.len() > limit {
                return Err(CatalogError::Budget);
            }
            let mut content = Vec::new();
            file.take(limit + 1)
                .read_to_end(&mut content)
                .map_err(|_| CatalogError::Unavailable)?;
            if content.len() as u64 > limit {
                return Err(CatalogError::Budget);
            }
            return Ok(content);
        }
        directory = child;
    }
    Err(CatalogError::Invalid)
}

/// No dependency fetching, current-directory lookup, native writes or automatic
/// activation. Caller loads only configured product distribution manifests.
pub fn load_supplied(
    root: &Path,
    manifest: &CatalogManifest,
    mode: CatalogMode,
) -> Result<Vec<LoadedRelease>, CatalogError> {
    manifest.validate()?;
    if manifest.fixture_only && mode != CatalogMode::Fixture {
        return Err(CatalogError::Authority);
    }
    let mut releases = Vec::new();
    let mut total = 0_usize;
    for artifact in &manifest.releases {
        let document = String::from_utf8(read_artifact(
            root,
            &artifact.bundle_path,
            64 * 1024 * 1024,
        )?)
        .map_err(|_| CatalogError::Invalid)?;
        total = total
            .checked_add(document.len())
            .ok_or(CatalogError::Budget)?;
        if total > 512 * 1024 * 1024 {
            return Err(CatalogError::Budget);
        }
        let actual_digest = format!("{:x}", Sha256::digest(document.as_bytes()));
        if actual_digest != artifact.content_digest {
            return Err(CatalogError::Identity);
        }
        let bundle = crate::model_bundle::parse(&document).map_err(|_| CatalogError::Invalid)?;
        let release = CatalogRelease::supplied(manifest, artifact, &bundle, &actual_digest)?;
        releases.push(LoadedRelease {
            release,
            bundle,
            document,
        });
    }
    Ok(releases)
}

/// Operator startup step using a configured, trusted product manifest. File and
/// contract checks finish before opening the atomic control-store transaction.
pub async fn install_supplied(
    store: &openmis_coordination::control::ControlStore,
    root: &Path,
    manifest: &CatalogManifest,
    mode: CatalogMode,
) -> Result<Vec<CatalogRelease>, CatalogError> {
    let loaded = load_supplied(root, manifest, mode)?;
    let entries: Vec<_> = loaded.iter().map(|r| (r.release(), r.document())).collect();
    store.install_supplied_catalog(manifest, &entries).await?;
    Ok(loaded.into_iter().map(|r| r.release).collect())
}

/// Inspect the supplied immutable definitions. Preserved native definitions
/// retain their separate native reader and are never promoted to catalog baselines.
pub async fn definition_bundle(
    store: &openmis_coordination::control::ControlStore,
    id: &str,
) -> Result<Option<ModelBundle>, CatalogError> {
    store
        .catalog_document(id)
        .await?
        .map(|document| {
            crate::model_bundle::parse(&document).map_err(|_| CatalogError::Unavailable)
        })
        .transpose()
}

/// Validated distribution snapshot. Loading never writes either database.
pub struct LoadedCatalog {
    manifest: CatalogManifest,
    releases: Vec<LoadedRelease>,
}
impl LoadedCatalog {
    pub fn manifest(&self) -> &CatalogManifest {
        &self.manifest
    }
    pub fn releases(&self) -> &[LoadedRelease] {
        &self.releases
    }
    /// Register immutable supplied resources in the control database only.
    /// Repeating the exact installation is idempotent; activation is separate.
    pub async fn install(
        &self,
        store: &openmis_coordination::control::ControlStore,
    ) -> Result<(), CatalogError> {
        let entries: Vec<_> = self
            .releases
            .iter()
            .map(|r| (r.release(), r.document()))
            .collect();
        store
            .install_supplied_catalog(&self.manifest, &entries)
            .await
    }
}

/// The manifest filename belongs to the distribution format, not a deployment path.
/// Manifest policy is trusted operator configuration, never client-supplied content.
pub fn load_distribution(root: &Path, mode: CatalogMode) -> Result<LoadedCatalog, CatalogError> {
    let manifest: CatalogManifest =
        serde_json::from_slice(&read_artifact(root, "manifest.json", 1024 * 1024)?)
            .map_err(|_| CatalogError::Invalid)?;
    let releases = load_supplied(root, &manifest, mode)?;
    Ok(LoadedCatalog { manifest, releases })
}
