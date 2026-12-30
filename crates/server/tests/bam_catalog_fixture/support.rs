//! Explicit pinned artifact preparation shared by full-content integration tests.
use openmis_domain::catalog::{AuthorityPolicy, CatalogManifest, SuppliedArtifact};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
pub fn prepared() -> (PathBuf, Value, CatalogManifest) {
    let path = PathBuf::from(
        std::env::var_os("OPENMIS_BAM_PREPARED_BUNDLE")
            .expect("Explicit pinned BAM artifact required"),
    );
    assert!(path.is_absolute());
    let document = std::fs::read_to_string(&path).unwrap();
    let evidence: Value =
        serde_json::from_str(include_str!("../../../../fixtures/manifests/bam-v0.json")).unwrap();
    let digest = format!("{:x}", Sha256::digest(document.as_bytes()));
    assert_eq!(digest, evidence["normalization"]["bundle_sha256"]);
    let bundle: Value = serde_json::from_str(&document).unwrap();
    let repository = bundle["provenance"]["sourceUri"]
        .as_str()
        .unwrap()
        .to_owned();
    let manifest = CatalogManifest {
        format: "openmis.catalog/1".into(),
        revision: "bam-catalog-read-fixture-1".into(),
        fixture_only: true,
        authorities: vec![AuthorityPolicy {
            id: "bam-maintainers-fixture".into(),
            repository: repository.clone(),
            revision: "fixture-policy-1".into(),
        }],
        releases: vec![SuppliedArtifact {
            provider: "BAM full-artifact fixture".into(),
            package_id: bundle["package"]["id"].as_str().unwrap().into(),
            generation: bundle["package"]["generation"].as_str().unwrap().into(),
            version: bundle["package"]["version"].as_str().unwrap().into(),
            source_repository: repository,
            source_revision: format!(
                "git:{}",
                bundle["provenance"]["sourceCommit"].as_str().unwrap()
            ),
            content_digest: digest,
            authority_ids: vec!["bam-maintainers-fixture".into()],
            bundle_path: path.file_name().unwrap().to_str().unwrap().into(),
        }],
    };
    (path, bundle, manifest)
}
