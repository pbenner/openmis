//! Independently installable, explicitly fixture-only supplied catalog.
use openmis_domain::{
    catalog::{AuthorityPolicy, CatalogManifest, CatalogRelease, SuppliedArtifact},
    metadata::bundle::ModelBundle,
};
use sha2::{Digest, Sha256};
pub fn fixture() -> (CatalogManifest, CatalogRelease, String) {
    let document = include_str!("../../fixtures/metadata/second-provider.bundle.json").to_owned();
    from_document(document, "catalog-fixture-1")
}
pub fn from_document(
    document: String,
    revision: &str,
) -> (CatalogManifest, CatalogRelease, String) {
    let bundle: ModelBundle = serde_json::from_str(&document).unwrap();
    let provenance = serde_json::to_value(&bundle.provenance).unwrap();
    let artifact = SuppliedArtifact {
        provider: "Quality fixture".into(),
        package_id: bundle.package.id.0.clone(),
        generation: bundle.package.generation.clone(),
        version: bundle.package.version.clone(),
        source_repository: bundle.provenance.source_uri.clone(),
        source_revision: format!(
            "sha256:{}",
            provenance["sourceArchiveDigest"]["value"].as_str().unwrap()
        ),
        content_digest: format!("{:x}", Sha256::digest(document.as_bytes())),
        authority_ids: vec!["quality-maintainers".into()],
        bundle_path: "quality.json".into(),
    };
    let manifest = CatalogManifest {
        format: "openmis.catalog/1".into(),
        revision: revision.into(),
        fixture_only: true,
        authorities: vec![AuthorityPolicy {
            id: "quality-maintainers".into(),
            repository: artifact.source_repository.clone(),
            revision: "policy-1".into(),
        }],
        releases: vec![artifact.clone()],
    };
    let release =
        CatalogRelease::supplied(&manifest, &artifact, &bundle, &artifact.content_digest).unwrap();
    (manifest, release, document)
}
