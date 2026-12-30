//! Object-safe application boundary for explicitly assembled HTTP services.
use super::{Error, ProcessAccess, ProcessServices, ProposalPreviews};
use crate::services::records::{Page, PageRequest};
use openmis_contracts::dto;
use openmis_coordination::operation::{OperationRecord, OperationRequest};
use std::{future::Future, pin::Pin};
type ResultFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;
pub trait ProcessApi: Send + Sync {
    fn list<'a>(
        &'a self,
        actor: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ResultFuture<'a, Page<dto::ProcessPage>>;
    fn get<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        revision: Option<&'a str>,
        now: i64,
    ) -> ResultFuture<'a, dto::ProcessDefinition>;
    fn submit(&self, request: OperationRequest, now: i64) -> ResultFuture<'_, OperationRecord>;
    fn receipt_visible<'a>(
        &'a self,
        actor: &'a str,
        record: &'a OperationRecord,
        now: i64,
    ) -> ResultFuture<'a, bool>;
}
impl<A: ProcessAccess, P: ProposalPreviews> ProcessApi for ProcessServices<A, P> {
    fn list<'a>(
        &'a self,
        actor: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ResultFuture<'a, Page<dto::ProcessPage>> {
        Box::pin(self.list(actor, page, now))
    }
    fn get<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        revision: Option<&'a str>,
        now: i64,
    ) -> ResultFuture<'a, dto::ProcessDefinition> {
        Box::pin(self.get(actor, id, revision, now))
    }
    fn submit(&self, request: OperationRequest, now: i64) -> ResultFuture<'_, OperationRecord> {
        Box::pin(self.submit(request, now))
    }
    fn receipt_visible<'a>(
        &'a self,
        actor: &'a str,
        record: &'a OperationRecord,
        now: i64,
    ) -> ResultFuture<'a, bool> {
        Box::pin(self.receipt_visible(actor, record, now))
    }
}
