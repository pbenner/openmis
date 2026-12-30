//! Immutable supplied catalog snapshots. Not exposed as candidate upload APIs.
use crate::control::ControlStore;
use openmis_domain::{
    catalog::{CatalogError, CatalogManifest, CatalogRelease, digest},
    metadata::bundle::ModelBundle,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn release_id(id: &str) -> bool {
    id.strip_prefix("schema:").is_some_and(digest)
}
fn checked_entries(
    manifest: &CatalogManifest,
    entries: &[(&CatalogRelease, &str)],
) -> Result<(), CatalogError> {
    manifest.validate()?;
    if entries.len() != manifest.releases.len() {
        return Err(CatalogError::Identity);
    }
    let mut ids = BTreeSet::new();
    let mut total = 0_usize;
    for (release, document) in entries {
        total = total
            .checked_add(document.len())
            .ok_or(CatalogError::Budget)?;
        if document.len() > 64 * 1024 * 1024 || total > 512 * 1024 * 1024 {
            return Err(CatalogError::Budget);
        }
        if !ids.insert(release.id()) {
            return Err(CatalogError::Identity);
        }
        let actual_digest = format!("{:x}", Sha256::digest(document.as_bytes()));
        if actual_digest != release.content_digest() {
            return Err(CatalogError::Identity);
        }
        let artifact = manifest
            .releases
            .iter()
            .find(|r| r.content_digest == actual_digest)
            .ok_or(CatalogError::Identity)?;
        // The server already checked the full shared schema. Rebind the stored
        // document to its trusted artifact, never trust serialized release flags.
        let bundle: ModelBundle =
            serde_json::from_str(document).map_err(|_| CatalogError::Invalid)?;
        if &CatalogRelease::supplied(manifest, artifact, &bundle, &actual_digest)? != *release {
            return Err(CatalogError::Identity);
        }
    }
    Ok(())
}
impl ControlStore {
    pub async fn catalog_manifest_snapshot(
        &self,
        revision: &str,
    ) -> Result<Option<Value>, CatalogError> {
        if revision.is_empty() || revision.len() > 512 {
            return Err(CatalogError::Invalid);
        }
        sqlx::query_scalar("SELECT snapshot FROM openmis_control.catalog_manifest WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND revision=$1")
            .bind(revision).fetch_optional(&self.pool).await.map_err(|_|CatalogError::Unavailable)
    }
    pub async fn catalog_release(&self, id: &str) -> Result<Option<CatalogRelease>, CatalogError> {
        if !release_id(id) {
            return Err(CatalogError::Invalid);
        }
        let value: Option<Value> = sqlx::query_scalar("SELECT metadata FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(id).fetch_optional(&self.pool).await.map_err(|_|CatalogError::Unavailable)?;
        value
            .map(|v| serde_json::from_value(v).map_err(|_| CatalogError::Unavailable))
            .transpose()
    }
    /// Application-owned distribution inputs only. Entire manifests install or
    /// roll back together; repeated identical installation is harmless.
    pub async fn install_supplied_catalog(
        &self,
        manifest: &CatalogManifest,
        entries: &[(&CatalogRelease, &str)],
    ) -> Result<(), CatalogError> {
        checked_entries(manifest, entries)?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| CatalogError::Unavailable)?;
        crate::model_activation::catalog_lock(&mut tx)
            .await
            .map_err(|_| CatalogError::Unavailable)?;
        // A prepared/decided activation owns its forthcoming immutable catalog
        // identity until publication or abort. Distribution updates cannot race
        // it and make publication fail after native commit.
        let ids: Vec<_> = entries.iter().map(|(r, _)| r.id()).collect();
        let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.model_activation_intent i JOIN openmis_control.operation o ON o.id=i.operation_id WHERE o.state NOT IN ('completed','failed','cancelled') AND o.decision IS DISTINCT FROM 'abort' AND (i.document->'catalog_release'->>'id'=ANY($1) OR i.document->'catalog_release'->>'policy_revision'=$2))")
            .bind(ids).bind(&manifest.revision).fetch_one(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
        if reserved {
            return Err(CatalogError::Conflict);
        }
        let installation: String =
            sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| CatalogError::Unavailable)?;
        for policy in &manifest.authorities {
            let snapshot = serde_json::to_value(policy).map_err(|_| CatalogError::Invalid)?;
            sqlx::query("INSERT INTO openmis_control.catalog_authority(installation_id,id,revision,policy) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(&installation).bind(&policy.id).bind(&policy.revision).bind(&snapshot).execute(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
            let stored: Value = sqlx::query_scalar("SELECT policy FROM openmis_control.catalog_authority WHERE installation_id=$1 AND id=$2 AND revision=$3")
                .bind(&installation).bind(&policy.id).bind(&policy.revision).fetch_one(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
            if stored != snapshot {
                return Err(CatalogError::Conflict);
            }
        }
        let snapshot = serde_json::to_value(manifest).map_err(|_| CatalogError::Invalid)?;
        sqlx::query("INSERT INTO openmis_control.catalog_manifest(installation_id,revision,snapshot) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(&installation).bind(&manifest.revision).bind(&snapshot).execute(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
        let stored: Value = sqlx::query_scalar("SELECT snapshot FROM openmis_control.catalog_manifest WHERE installation_id=$1 AND revision=$2")
            .bind(&installation).bind(&manifest.revision).fetch_one(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
        if stored != snapshot {
            return Err(CatalogError::Conflict);
        }
        let mut changed = false;
        for (release, document) in entries {
            let metadata = serde_json::to_value(release).map_err(|_| CatalogError::Invalid)?;
            let inserted = sqlx::query("INSERT INTO openmis_control.catalog_release(installation_id,id,package_id,generation,version,manifest_revision,metadata,document) VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING")
                .bind(&installation).bind(release.id()).bind(release.package_id()).bind(release.generation()).bind(release.version()).bind(&manifest.revision).bind(&metadata).bind(document)
                .execute(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
            changed |= inserted.rows_affected() != 0;
            let matches: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.catalog_release WHERE installation_id=$1 AND id=$2 AND metadata=$3 AND document=$4)")
                .bind(&installation).bind(release.id()).bind(metadata).bind(document).fetch_one(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
            if !matches {
                return Err(CatalogError::Conflict);
            }
        }
        if changed {
            sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('models:catalog',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
                .execute(&mut *tx).await.map_err(|_|CatalogError::Unavailable)?;
        }
        tx.commit().await.map_err(|_| CatalogError::Unavailable)
    }
    /// Stable keyset paging over small release metadata, never whole bundles.
    pub async fn catalog_releases(
        &self,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Vec<CatalogRelease>, CatalogError> {
        if !(1..=256).contains(&limit) || after.is_some_and(|id| !release_id(id)) {
            return Err(CatalogError::Invalid);
        }
        let values: Vec<Value> = sqlx::query_scalar("SELECT metadata FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND ($1::text IS NULL OR id>$1) ORDER BY id LIMIT $2")
            .bind(after).bind(i64::from(limit)).fetch_all(&self.pool).await.map_err(|_|CatalogError::Unavailable)?;
        values
            .into_iter()
            .map(|value| serde_json::from_value(value).map_err(|_| CatalogError::Unavailable))
            .collect()
    }
    pub async fn catalog_document(&self, id: &str) -> Result<Option<String>, CatalogError> {
        self.catalog_document_bounded(id, 64 * 1024 * 1024).await
    }
    /// Check the logical document size in PostgreSQL before transferring its
    /// bytes into an application response buffer.
    pub async fn catalog_document_bounded(
        &self,
        id: &str,
        max_bytes: usize,
    ) -> Result<Option<String>, CatalogError> {
        if !release_id(id) || !(1024..=64 * 1024 * 1024).contains(&max_bytes) {
            return Err(CatalogError::Invalid);
        }
        let row:Option<(i64,Option<String>)>=sqlx::query_as("SELECT octet_length(document)::bigint,CASE WHEN octet_length(document)<=$2 THEN document END FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(id).bind(max_bytes as i64).fetch_optional(&self.pool).await.map_err(|_|CatalogError::Unavailable)?;
        match row {
            None => Ok(None),
            Some((size, _)) if size > max_bytes as i64 => Err(CatalogError::Budget),
            Some((_, Some(document))) => Ok(Some(document)),
            Some((_, None)) => Err(CatalogError::Unavailable),
        }
    }
    pub async fn catalog_manifest(
        &self,
        revision: &str,
    ) -> Result<Option<CatalogManifest>, CatalogError> {
        if revision.is_empty() || revision.len() > 512 {
            return Err(CatalogError::Invalid);
        }
        let value: Option<Value> = sqlx::query_scalar("SELECT snapshot FROM openmis_control.catalog_manifest WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND revision=$1")
            .bind(revision).fetch_optional(&self.pool).await.map_err(|_|CatalogError::Unavailable)?;
        value
            .map(|v| serde_json::from_value(v).map_err(|_| CatalogError::Unavailable))
            .transpose()
    }
}
