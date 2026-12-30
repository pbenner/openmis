//! Rebind immutable supplied and reviewed catalog documents to their origins.
use super::*;
use std::{future::Future, pin::Pin};
type Loaded = (CatalogRelease, ModelBundle, bool);
pub(super) async fn load(
    control: &ControlStore,
    id: &str,
    mode: ReviewMode,
) -> Result<Loaded, ReviewError> {
    load_in(control, id, mode, &mut BTreeSet::new(), &mut 0).await
}
fn load_in<'a>(
    control: &'a ControlStore,
    id: &'a str,
    mode: ReviewMode,
    ancestors: &'a mut BTreeSet<String>,
    bytes: &'a mut usize,
) -> Pin<Box<dyn Future<Output = Result<Loaded, ReviewError>> + Send + 'a>> {
    Box::pin(async move {
        if ancestors.len() >= 32 || !ancestors.insert(id.into()) {
            return Err(ReviewError::Rejected);
        }
        let release = control
            .catalog_release(id)
            .await
            .map_err(|_| ReviewError::Unavailable)?
            .ok_or(ReviewError::Rejected)?;
        let document = control
            .catalog_document(id)
            .await
            .map_err(|_| ReviewError::Unavailable)?
            .ok_or(ReviewError::Unavailable)?;
        *bytes = bytes
            .checked_add(document.len())
            .ok_or(ReviewError::Capacity)?;
        if *bytes > 512 * 1024 * 1024 {
            return Err(ReviewError::Capacity);
        }
        let digest = format!("{:x}", Sha256::digest(document.as_bytes()));
        if digest != release.content_digest() {
            return Err(ReviewError::Rejected);
        }
        let bundle = crate::model_bundle::parse(&document).map_err(|_| ReviewError::Rejected)?;
        let fixture_only = if let Some(origin) = release.reviewed_origin() {
            if mode == ReviewMode::Production && origin.fixture_only {
                return Err(ReviewError::Rejected);
            }
            if control
                .catalog_manifest_snapshot(release.policy_revision())
                .await
                .map_err(|_| ReviewError::Unavailable)?
                != release.reviewed_manifest()
            {
                return Err(ReviewError::Rejected);
            }
            let record = control
                .proposal_record(
                    &origin.proposal_id,
                    Some(&origin.proposal_resource_revision),
                )
                .await
                .map_err(|_| ReviewError::Unavailable)?;
            let mut sources = Vec::new();
            let mut fixture = false;
            for base in &origin.lineage.release_ids {
                let (base, _, is_fixture) = load_in(control, base, mode, ancestors, bytes).await?;
                fixture |= is_fixture;
                sources.push(base);
            }
            if CatalogRelease::reviewed(&record, &sources, fixture, |b| {
                format!("{:x}", Sha256::digest(b))
            })
            .map_err(|_| ReviewError::Rejected)?
                != release
            {
                return Err(ReviewError::Rejected);
            }
            fixture
        } else {
            let manifest = control
                .catalog_manifest(release.policy_revision())
                .await
                .map_err(|_| ReviewError::Unavailable)?
                .ok_or(ReviewError::Unavailable)?;
            if mode == ReviewMode::Production && manifest.fixture_only {
                return Err(ReviewError::Rejected);
            }
            let artifact = manifest
                .releases
                .iter()
                .find(|r| r.content_digest == digest)
                .ok_or(ReviewError::Rejected)?;
            if CatalogRelease::supplied(&manifest, artifact, &bundle, &digest)
                .map_err(|_| ReviewError::Rejected)?
                != release
            {
                return Err(ReviewError::Rejected);
            }
            manifest.fixture_only
        };
        ancestors.remove(id);
        Ok((release, bundle, fixture_only))
    })
}
