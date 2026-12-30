//! Supplied catalog trust is configuration outside candidate content.
use openmis_domain::catalog::{AuthorityPolicy, CatalogManifest, SuppliedArtifact};
use openmis_server::catalog::{CatalogMode, load_supplied};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

fn fixture() -> (PathBuf, CatalogManifest) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "openmis catalog ü {}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let document = include_bytes!("../../../fixtures/metadata/second-provider.bundle.json");
    fs::write(root.join("quality.json"), document).unwrap();
    let bundle: serde_json::Value = serde_json::from_slice(document).unwrap();
    let source_revision = format!(
        "sha256:{}",
        bundle["provenance"]["sourceArchiveDigest"]["value"]
            .as_str()
            .unwrap()
    );
    let policy = AuthorityPolicy {
        id: "quality-maintainers".into(),
        repository: bundle["provenance"]["sourceUri"].as_str().unwrap().into(),
        revision: "fixture-1".into(),
    };
    let artifact = SuppliedArtifact {
        provider: "Quality fixture".into(),
        package_id: "org.openmis.fixtures.quality".into(),
        generation: "quality-v1".into(),
        version: "1.0.0".into(),
        source_repository: policy.repository.clone(),
        source_revision,
        content_digest: format!("{:x}", Sha256::digest(document)),
        authority_ids: vec![policy.id.clone()],
        bundle_path: "quality.json".into(),
    };
    (
        root,
        CatalogManifest {
            format: "openmis.catalog/1".into(),
            revision: "fixture-1".into(),
            fixture_only: true,
            authorities: vec![policy],
            releases: vec![artifact],
        },
    )
}

#[test]
fn supplied_definitions_are_inspectable_without_being_natively_active() {
    let (root, manifest) = fixture();
    let catalog = load_supplied(&root, &manifest, CatalogMode::Fixture).unwrap();
    assert_eq!(catalog.len(), 1);
    let entry = &catalog[0];
    assert_eq!(entry.release().authority_ids(), &["quality-maintainers"]);
    assert_eq!(entry.bundle().definitions.property_definitions.len(), 2);
    assert!(!entry.release().native_active());
    assert!(load_supplied(&root, &manifest, CatalogMode::Production).is_err());
}

#[test]
fn source_or_digest_mismatch_and_unconfigured_authority_fail() {
    let (root, manifest) = fixture();
    for field in ["digest", "source", "authority"] {
        let mut changed = manifest.clone();
        match field {
            "digest" => changed.releases[0].content_digest = "0".repeat(64),
            "source" => {
                changed.releases[0].source_revision =
                    "git:0000000000000000000000000000000000000000".into()
            }
            "authority" => changed.releases[0].authority_ids = vec!["caller-approved".into()],
            _ => unreachable!(),
        }
        assert!(
            load_supplied(&root, &changed, CatalogMode::Fixture).is_err(),
            "{field}"
        );
    }
}

#[test]
fn supplied_resource_paths_are_relative_and_anchored() {
    let (root, mut manifest) = fixture();
    for path in ["../quality.json", "/etc/passwd", "a/../../quality.json"] {
        manifest.releases[0].bundle_path = path.into();
        assert!(load_supplied(&root, &manifest, CatalogMode::Fixture).is_err());
    }
    let link = root.join("escape.json");
    if !link.exists() {
        std::os::unix::fs::symlink("/etc/passwd", &link).unwrap();
    }
    manifest.releases[0].bundle_path = "escape.json".into();
    assert!(load_supplied(&root, &manifest, CatalogMode::Fixture).is_err());
}

#[test]
fn distribution_manifest_is_bounded_anchored_and_verified_before_installation() {
    use openmis_server::catalog::load_distribution;
    let (root, manifest) = fixture();
    let file = root.join("manifest.json");
    fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let loaded = load_distribution(&root, CatalogMode::Fixture).unwrap();
    assert_eq!(loaded.manifest(), &manifest);
    assert_eq!(loaded.releases().len(), 1);
    assert!(load_distribution(&root, CatalogMode::Production).is_err());
    fs::write(root.join("quality.json"), "{}").unwrap();
    assert!(load_distribution(&root, CatalogMode::Fixture).is_err());
    fs::write(&file, vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert!(load_distribution(&root, CatalogMode::Fixture).is_err());
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(root.join("quality.json"), &file).unwrap();
    assert!(load_distribution(&root, CatalogMode::Fixture).is_err());
}
