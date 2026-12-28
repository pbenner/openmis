//! Fresh read-only database observations plus a trusted local collector for facts
//! outside SQL. Public profile IDs never become paths, URLs or executable names.
use super::Error;
use openmis_compatibility::assessment::{
    Assessment, InstallationObservation, Profile, catalog::CatalogReader,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

pub trait LocalObservations: Send + Sync {
    /// Reinspect artifacts/runtime and, when requested, committed storage. Do not
    /// substitute an uploaded observation or an old successful report.
    fn collect(
        &self,
        include_storage: bool,
    ) -> Pin<Box<dyn Future<Output = Result<InstallationObservation, Error>> + Send + '_>>;
}
pub struct AssessmentSource {
    profile: Profile,
    databases: BTreeMap<String, CatalogReader>,
    local: Arc<dyn LocalObservations>,
}
impl AssessmentSource {
    pub fn new(
        profile: Profile,
        databases: BTreeMap<String, CatalogReader>,
        local: Arc<dyn LocalObservations>,
    ) -> Result<Self, Error> {
        Profile::from_json(&serde_json::to_vec(&profile).map_err(|_| Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        if databases.keys().map(String::as_str).collect::<Vec<_>>()
            != ["main", "messages", "pathinfo"]
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            profile,
            databases,
            local,
        })
    }
    pub fn label(&self) -> String {
        format!("openBIS {} ({})", self.profile.release, self.profile.id)
    }
    pub fn profile_id(&self) -> &str {
        &self.profile.id
    }
    pub(super) async fn collect(&self, include_storage: bool) -> Result<Value, Error> {
        let mut observed = self.local.collect(include_storage).await?;
        observed.databases.clear();
        for (kind, reader) in &self.databases {
            observed.databases.insert(
                kind.clone(),
                reader.inspect().await.map_err(|_| Error::Unavailable)?,
            );
        }
        if !include_storage {
            observed.stores.clear();
        }
        let assessment =
            Assessment::evaluate(&self.profile, &observed).map_err(|_| Error::Invalid)?;
        let hash = |value: &Value| format!("{:x}", Sha256::digest(value.to_string().as_bytes()));
        let schemas = serde_json::to_value(&observed.databases).map_err(|_| Error::Unavailable)?;
        let storage = serde_json::to_value(&observed.stores).map_err(|_| Error::Unavailable)?;
        Ok(
            json!({"release":assessment.release,"release_bundle_sha256":assessment.release_bundle_sha256,"source_commit":assessment.source_commit,"database_revision":observed.databases.iter().map(|(kind,d)|format!("{kind}:{}",d.revision)).collect::<Vec<_>>().join(","),"schema_manifest_id":hash(&schemas),"storage_manifest_id":hash(&storage),"state":assessment.state,"issues":assessment.issues.into_iter().map(|i|json!({"code":i.category,"severity":"blocker","resource":i.resource,"description":i.description,"remediation":i.remediation})).collect::<Vec<_>>(),"certified_capabilities":assessment.certified_capabilities}),
        )
    }
}
