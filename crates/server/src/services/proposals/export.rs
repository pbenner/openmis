use super::*;
use crate::review::{
    authority::AuthorityRegistry,
    package::{self, SourceArtifact},
    verifier::ReviewError,
};
impl<A: ProposalAccess> ProposalServices<A> {
    /// Authorized offline export. A concurrent edit cannot be returned as if its
    /// older diff described the current proposal. CPU work retains its capacity
    /// permit even if the request times out while the export finishes.
    pub async fn export_review_package(
        &self,
        actor: &str,
        id: &str,
        registry: &AuthorityRegistry,
        now: i64,
    ) -> Result<dto::SchemaReviewPackage, Error> {
        let slot = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            let proposal = self.read(actor, id, None, now).await?;
            let revision = proposal.revision.clone();
            if proposal.lineage.release_ids.len() > 512 {
                return Err(Error::Capacity);
            }
            let mut sources = Vec::new();
            let mut bytes = 0;
            for id in &proposal.lineage.release_ids {
                let release = self
                    .control
                    .catalog_release(id)
                    .await
                    .map_err(|_| Error::Unavailable)?
                    .ok_or(Error::Unavailable)?;
                let document = self
                    .control
                    .catalog_document(id)
                    .await
                    .map_err(|_| Error::Unavailable)?
                    .ok_or(Error::Unavailable)?;
                bytes += document.len();
                if bytes > 512 * 1024 * 1024 {
                    return Err(Error::Capacity);
                }
                sources.push((release, document));
            }
            let registry = registry.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _slot = slot;
                let sources: Vec<_> = sources
                    .iter()
                    .map(|(release, document)| SourceArtifact { release, document })
                    .collect();
                package::export(&proposal, &sources, &registry)
            })
            .await
            .map_err(|_| Error::Unavailable)?
            .map_err(|e| match e {
                ReviewError::Capacity => Error::Capacity,
                ReviewError::Rejected | ReviewError::Invalid => Error::Invalid,
                _ => Error::Unavailable,
            })?;
            if self.read(actor, id, None, now).await?.revision != revision {
                return Err(Error::Precondition);
            }
            Ok(result)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
