use super::{Error, ProposalAccess, ProposalServices};
use crate::services::processes::{Error as ProcessError, PendingPreview, ProposalPreviews};
use std::{collections::BTreeSet, sync::Arc};
impl<A: ProposalAccess> ProposalPreviews for Arc<ProposalServices<A>> {
    async fn load(&self, actor: &str, ids: &[String]) -> Result<Vec<PendingPreview>, ProcessError> {
        if ids.len() > 64 || ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
            return Err(ProcessError::Invalid);
        }
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| ProcessError::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            let mut previews = Vec::new();
            let mut bytes = 0;
            for id in ids {
                let record = self.read(actor, id, None, 0).await.map_err(|e| match e {
                    Error::NotFound => ProcessError::NotFound,
                    Error::Forbidden => ProcessError::Forbidden,
                    Error::Capacity => ProcessError::Capacity,
                    _ => ProcessError::Unavailable,
                })?;
                bytes += serde_json::to_vec(&record.draft.candidate_bundle)
                    .map_err(|_| ProcessError::Unavailable)?
                    .len();
                if bytes > 512 * 1024 * 1024 {
                    return Err(ProcessError::Capacity);
                }
                previews.push(PendingPreview {
                    proposal_id: record.id,
                    base_release_ids: record.draft.base_schema_release_ids,
                    bundle: record.draft.candidate_bundle,
                });
            }
            Ok(previews)
        })
        .await
        .map_err(|_| ProcessError::Unavailable)?
    }
}
