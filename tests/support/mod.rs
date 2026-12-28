//! Prerequisite helpers; loading evidence paths alone never certifies compatibility.

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

// Artifact identity for the sole initial target; sourced from sources.lock.json.
pub const REFERENCE_RELEASE_SHA256: &str =
    "7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c";

pub fn reference_manifest() -> Result<serde_json::Value, Box<dyn Error>> {
    let path = PathBuf::from(std::env::var("OPENMIS_FIXTURE_MANIFEST").map_err(|_| {
        "Set OPENMIS_FIXTURE_MANIFEST to the verified T011 manifest; integration is not skipped"
    })?);
    load_reference_manifest(&path)
}

pub fn load_reference_manifest(path: &Path) -> Result<serde_json::Value, Box<dyn Error>> {
    if !path.is_absolute() {
        return Err("The reference manifest path must be absolute".into());
    }
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    if manifest["release"] != "7.0.0" {
        return Err("The initial integration fixture must target openBIS 7.0.0".into());
    }
    if manifest["release_bundle_sha256"] != REFERENCE_RELEASE_SHA256 {
        return Err(
            "Reference release bundle SHA-256 does not match the pinned 7.0.0 artifact".into(),
        );
    }
    if !manifest["source_commit"].is_null() {
        let valid = manifest["source_commit"].as_str().is_some_and(|commit| {
            commit.len() == 40
                && commit
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
        if !valid {
            return Err(
                "Optional verified source commit must be a full lowercase commit ID".into(),
            );
        }
    }
    let parent = path.parent().ok_or("Manifest has no parent directory")?;
    for field in ["schema_manifest", "storage_manifest", "oracle_observations"] {
        let value = manifest[field]
            .as_str()
            .ok_or_else(|| format!("Missing {field} evidence path"))?;
        if value.is_empty() || !parent.join(value).is_file() {
            return Err(format!("Missing {field} evidence file").into());
        }
    }
    Ok(manifest)
}
