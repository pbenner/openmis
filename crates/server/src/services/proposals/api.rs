//! Explicit HTTP assembly binds a proposal service to its trusted source verifier.
use super::*;
use crate::{
    review::verifier::{SourceReviewer, Verifier},
    services::records::PageRequest,
};
use std::pin::Pin;
type ApiFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;
pub struct ProposalView {
    pub json: String,
    pub revision: String,
}
pub trait ProposalApi: Send + Sync {
    fn list<'a>(
        &'a self,
        actor: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ApiFuture<'a, ProposalView>;
    fn get<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        revision: Option<&'a str>,
        now: i64,
    ) -> ApiFuture<'a, ProposalView>;
    fn export<'a>(&'a self, actor: &'a str, id: &'a str, now: i64) -> ApiFuture<'a, ProposalView>;
    fn submit(&self, request: OperationRequest, now: i64) -> ApiFuture<'_, OperationRecord>;
    fn receipt_visible<'a>(
        &'a self,
        actor: &'a str,
        record: &'a OperationRecord,
        now: i64,
    ) -> ApiFuture<'a, bool>;
}
pub struct ProposalHttpServices<A, S> {
    services: Arc<ProposalServices<A>>,
    verifier: Verifier<S>,
    encoding: Arc<tokio::sync::Semaphore>,
}
impl<A: ProposalAccess, S: SourceReviewer> ProposalHttpServices<A, S> {
    pub fn new(
        services: Arc<ProposalServices<A>>,
        verifier: Verifier<S>,
        max_concurrent: usize,
    ) -> Result<Self, Error> {
        if !(1..=4).contains(&max_concurrent) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            services,
            verifier,
            encoding: Arc::new(tokio::sync::Semaphore::new(max_concurrent)),
        })
    }
    async fn view<T, F, Fut>(
        &self,
        actor: &str,
        now: i64,
        limit: usize,
        work: F,
    ) -> Result<ProposalView, Error>
    where
        T: Wire + Send + 'static,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(T, String), Error>>,
    {
        let slot = self
            .encoding
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.services.deadline, async {
            let before = self.services.control.proposal_read_revision().await?;
            let (value, revision) = work().await?;
            let view = tokio::task::spawn_blocking(move || {
                let _slot = slot;
                let json = value.to_json().map_err(|_| Error::Unavailable)?;
                if json.len() > limit {
                    return Err(Error::Capacity);
                }
                Ok(ProposalView { json, revision })
            })
            .await
            .map_err(|_| Error::Unavailable)??;
            self.services
                .access
                .authorize(actor, Action::Read, None, now)
                .await?;
            if self.services.control.proposal_read_revision().await? != before {
                return Err(Error::Unavailable);
            }
            Ok(view)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
impl<A: ProposalAccess, S: SourceReviewer> ProposalApi for ProposalHttpServices<A, S> {
    fn list<'a>(
        &'a self,
        actor: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ApiFuture<'a, ProposalView> {
        Box::pin(self.view(actor, now, 72 * 1024 * 1024, move || async move {
            let p = self.services.list(actor, page, now).await?;
            Ok((p.value, p.revision))
        }))
    }
    fn get<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        revision: Option<&'a str>,
        now: i64,
    ) -> ApiFuture<'a, ProposalView> {
        Box::pin(self.view(actor, now, 72 * 1024 * 1024, move || async move {
            let p = self.services.get(actor, id, revision, now).await?;
            let revision = p.revision.0.clone();
            Ok((p, revision))
        }))
    }
    fn export<'a>(&'a self, actor: &'a str, id: &'a str, now: i64) -> ApiFuture<'a, ProposalView> {
        Box::pin(
            self.view(actor, now, 192 * 1024 * 1024, move || async move {
                let p = self
                    .services
                    .export_review_package(actor, id, self.verifier.registry(), now)
                    .await?;
                let revision = p.proposal.revision.0.clone();
                Ok((p, revision))
            }),
        )
    }
    fn submit(&self, request: OperationRequest, now: i64) -> ApiFuture<'_, OperationRecord> {
        Box::pin(async move {
            if request.identity.operation_id == "check_schema_proposal_review" {
                self.services
                    .check_reviews(request, &self.verifier, now)
                    .await
            } else {
                self.services.submit(request, now).await
            }
        })
    }
    fn receipt_visible<'a>(
        &'a self,
        actor: &'a str,
        record: &'a OperationRecord,
        now: i64,
    ) -> ApiFuture<'a, bool> {
        Box::pin(self.services.receipt_visible(actor, record, now))
    }
}
