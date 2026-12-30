//! Explicit, authorized preview input. Candidates never enter the supplied
//! catalog, and the publication path rejects every pending proposal reference.
use super::Error;
use openmis_domain::{metadata::bundle::ModelBundle, process::ProcessDraft};
use std::{collections::BTreeSet, future::Future};
pub struct PendingPreview {
    pub proposal_id: String,
    pub base_release_ids: Vec<String>,
    pub bundle: ModelBundle,
}
pub trait ProposalPreviews: Send + Sync {
    /// Resolve authorized proposal drafts with bounded artifact reads. Unavailable
    /// or unknown IDs fail; caller-controlled candidate bodies are not this port.
    fn load(
        &self,
        actor: &str,
        ids: &[String],
    ) -> impl Future<Output = Result<Vec<PendingPreview>, Error>> + Send;
}
pub struct NoProposalPreviews;
impl ProposalPreviews for NoProposalPreviews {
    async fn load(&self, _actor: &str, ids: &[String]) -> Result<Vec<PendingPreview>, Error> {
        if ids.is_empty() {
            Ok(vec![])
        } else {
            Err(Error::NotFound)
        }
    }
}
pub(super) fn validate(draft: &ProcessDraft, previews: &[PendingPreview]) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    let mut bytes = 0;
    for preview in previews {
        if !ids.insert(&preview.proposal_id)
            || preview.base_release_ids.is_empty()
            || preview
                .base_release_ids
                .iter()
                .any(|id| !draft.schema_release_ids.contains(id))
        {
            return Err(Error::Invalid);
        }
        let document = serde_json::to_string(&preview.bundle).map_err(|_| Error::Invalid)?;
        bytes += document.len();
        if document.len() > 64 * 1024 * 1024 || bytes > 512 * 1024 * 1024 {
            return Err(Error::Capacity);
        }
        crate::model_bundle::parse(&document).map_err(|_| Error::Invalid)?;
    }
    if ids != draft.proposal_ids.iter().collect() {
        return Err(Error::NotFound);
    }
    Ok(())
}
