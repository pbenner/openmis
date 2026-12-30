//! Offline distribution assembly. Trust comes from the reviewed build plan;
//! bundles, local proposals and callers cannot nominate their own approval policy.
use openmis_domain::catalog::{CatalogManifest, CatalogRelease, digest};
use openmis_server::catalog::{CatalogMode, load_distribution, read_artifact};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Assemble pinned resources into a fresh, relocatable distribution directory.
    Build {
        #[arg(long)]
        root: Option<PathBuf>,
        /// Absolute reviewed build-plan path; defaults to dev/catalog/package.json in the checkout.
        #[arg(long)]
        plan: Option<PathBuf>,
        /// Named artifact, e.g. --input bam-bundle=/absolute/preparation/bundle.json.
        #[arg(long, value_parser = input)]
        input: Vec<(String, PathBuf)>,
        /// Absolute, nonexistent output directory with an existing parent.
        #[arg(long)]
        output: PathBuf,
    },
    /// Recheck a packaged catalog offline. Does not install or activate anything.
    Verify {
        #[arg(long)]
        directory: PathBuf,
        /// Explicitly allow a synthetic fixture catalog; never used by server startup.
        #[arg(long)]
        fixture: bool,
    },
}
fn input(value: &str) -> Result<(String, PathBuf), String> {
    let (name, path) = value
        .split_once('=')
        .ok_or("Input must be NAME=ABSOLUTE_PATH")?;
    if name.is_empty() || !Path::new(path).is_absolute() {
        return Err("Input must be NAME=ABSOLUTE_PATH".into());
    }
    Ok((name.into(), path.into()))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    format: String,
    files: Vec<Artifact>,
    catalogs: Vec<Catalog>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    source: Source,
    path: String,
    sha256: String,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Workspace { path: String },
    Input { name: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    directory: String,
    fixture_only: bool,
}
fn relative(value: &str) -> Result<&Path, String> {
    let path = Path::new(value);
    if value.is_empty()
        || value.contains('\\')
        || path.components().count() > 64
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("Distribution names must be nonempty anchored relative paths".into());
    }
    Ok(path)
}
fn absolute(path: &Path) -> Result<(PathBuf, String), String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Artifact paths must be absolute without parent traversal".into());
    }
    let parent = path.parent().ok_or("Artifact parent missing")?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Artifact name invalid")?;
    Ok((parent.to_owned(), name.to_owned()))
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let (root, name) = absolute(path)?;
    read_artifact(&root, &name, limit)
        .map_err(|e| format!("Cannot read configured artifact: {e:?}"))
}
fn verify_catalogs(plan: &Plan, files: &BTreeMap<PathBuf, Vec<u8>>) -> Result<(), String> {
    let mut directories = BTreeSet::new();
    for catalog in &plan.catalogs {
        let prefix = if catalog.directory.is_empty() {
            Path::new("")
        } else {
            relative(&catalog.directory)?
        };
        if !directories.insert(prefix) {
            return Err("Duplicate catalog directory".into());
        }
        let data = files
            .get(&prefix.join("manifest.json"))
            .ok_or("Catalog manifest missing from package")?;
        if data.len() > 1024 * 1024 {
            return Err("Catalog manifest exceeds resource budget".into());
        }
        let manifest: CatalogManifest =
            serde_json::from_slice(data).map_err(|_| "Invalid catalog manifest")?;
        manifest
            .validate()
            .map_err(|e| format!("Catalog policy rejected: {e:?}"))?;
        if manifest.fixture_only != catalog.fixture_only || manifest.releases.is_empty() {
            return Err("Catalog mode or content mismatch".into());
        }
        for artifact in &manifest.releases {
            let data = files
                .get(&prefix.join(relative(&artifact.bundle_path)?))
                .ok_or("Catalog bundle missing from package")?;
            let actual = format!("{:x}", Sha256::digest(data));
            let document = std::str::from_utf8(data).map_err(|_| "Bundle is not UTF-8")?;
            let bundle = openmis_server::model_bundle::parse(document)
                .map_err(|_| "Bundle contract rejected")?;
            CatalogRelease::supplied(&manifest, artifact, &bundle, &actual)
                .map_err(|e| format!("Bundle provenance rejected: {e:?}"))?;
        }
    }
    if !plan
        .catalogs
        .iter()
        .any(|c| c.directory.is_empty() && !c.fixture_only)
    {
        return Err("Package must contain a production catalog at its root".into());
    }
    Ok(())
}
/// Every input, hash, contract and source binding passes before output is created.
fn build(
    root: &Path,
    plan_file: &Path,
    inputs: &[(String, PathBuf)],
    output: &Path,
) -> Result<(), String> {
    let plan: Plan = serde_json::from_slice(&read(plan_file, 2 * 1024 * 1024)?)
        .map_err(|_| "Invalid catalog build plan")?;
    if plan.format != "openmis.catalog-package/1"
        || plan.files.is_empty()
        || plan.files.len() > 1024
        || plan.catalogs.len() > 256
    {
        return Err("Unsupported or excessive catalog build plan".into());
    }
    let (parent, name) = absolute(output)?;
    let parent = parent
        .canonicalize()
        .map_err(|_| "Output parent must exist")?;
    let output = parent.join(name);
    if fs::symlink_metadata(&output).is_ok() {
        return Err("Output already exists; choose a fresh directory".into());
    }
    let inputs_map: BTreeMap<_, _> = inputs.iter().map(|(n, p)| (n, p)).collect();
    if inputs_map.len() != inputs.len() {
        return Err("Duplicate named input".into());
    }
    let mut used = BTreeSet::new();
    let mut files = BTreeMap::new();
    let mut total = 0_usize;
    for artifact in &plan.files {
        let target = relative(&artifact.path)?.to_owned();
        if !digest(&artifact.sha256) {
            return Err("Invalid pinned artifact digest".into());
        }
        let data = match &artifact.source {
            Source::Workspace { path } => read_artifact(root, path, 64 * 1024 * 1024)
                .map_err(|e| format!("Workspace artifact rejected: {path}: {e:?}"))?,
            Source::Input { name } => {
                used.insert(name);
                read(
                    inputs_map
                        .get(name)
                        .ok_or_else(|| format!("Missing --input {name}=ABSOLUTE_PATH"))?,
                    64 * 1024 * 1024,
                )?
            }
        };
        if format!("{:x}", Sha256::digest(&data)) != artifact.sha256 {
            return Err(format!("Pinned digest mismatch: {}", artifact.path));
        }
        total = total
            .checked_add(data.len())
            .ok_or("Package size overflow")?;
        if total > 512 * 1024 * 1024 {
            return Err("Package resource budget exceeded".into());
        }
        if files.insert(target, data).is_some() {
            return Err("Duplicate packaged filename".into());
        }
    }
    if inputs_map.keys().any(|k| !used.contains(k)) {
        return Err("Unused named input".into());
    }
    for file in files.keys() {
        if file.ancestors().skip(1).any(|p| files.contains_key(p)) {
            return Err("Packaged file/directory collision".into());
        }
    }
    verify_catalogs(&plan, &files)?;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&output)
        .map_err(|e| format!("Cannot create fresh output: {e}"))?;
    // The root manifest is written last. Interrupted output is never a usable
    // catalog with partially written bundles. Nothing existing is overwritten.
    for (name, data) in files
        .iter()
        .filter(|(p, _)| p.as_path() != Path::new("manifest.json"))
        .chain(files.get_key_value(Path::new("manifest.json")))
    {
        let path = output.join(name);
        fs::create_dir_all(path.parent().ok_or("Output parent missing")?)
            .map_err(|e| e.to_string())?;
        let mut file = fs::File::create_new(&path).map_err(|e| e.to_string())?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    println!(
        "Catalog packaged: {} files, {} bytes, {} catalogs; no activation",
        files.len(),
        total,
        plan.catalogs.len()
    );
    Ok(())
}
pub fn run(command: &Command) -> Result<(), String> {
    match command {
        Command::Build {
            root,
            plan,
            input,
            output,
        } => {
            let root = super::workspace_root(root.as_deref())?;
            let plan = plan
                .clone()
                .unwrap_or_else(|| root.join("dev/catalog/package.json"));
            build(&root, &plan, input, output)
        }
        Command::Verify { directory, fixture } => {
            let mode = if *fixture {
                CatalogMode::Fixture
            } else {
                CatalogMode::Production
            };
            let catalog = load_distribution(directory, mode)
                .map_err(|e| format!("Catalog rejected: {e:?}"))?;
            println!(
                "{}",
                serde_json::json!({"manifest_revision":catalog.manifest().revision,"fixture_only":catalog.manifest().fixture_only,"releases":catalog.releases().iter().map(|r|r.release()).collect::<Vec<_>>(),"native_activation":false})
            );
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/metadata/catalog_package.rs"]
mod tests;
