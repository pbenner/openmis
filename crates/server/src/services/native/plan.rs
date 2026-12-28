use super::*;
use openmis_compatibility::openbis_7_0::{
    lifecycle::PlannedLifecycle,
    mutations::{PlannedCreation, PlannedOrganization, PlannedResearch},
    records::{RecordKind, record_resource},
    relations::PlannedRelation,
};
use sqlx::PgConnection;

pub(super) enum Plan {
    Organization(Box<PlannedOrganization>),
    Creation(Box<PlannedCreation>),
    Research(Box<PlannedResearch>),
    Relation(Box<PlannedRelation>),
    Lifecycle(Box<PlannedLifecycle>),
}
macro_rules! each {
    ($self:expr, $plan:ident, $body:expr) => {
        match $self {
            Plan::Organization($plan) => $body,
            Plan::Creation($plan) => $body,
            Plan::Research($plan) => $body,
            Plan::Relation($plan) => $body,
            Plan::Lifecycle($plan) => $body,
        }
    };
}
impl Plan {
    pub fn creation_scope(&self) -> Option<&openmis_domain::authorization::Resource> {
        match self {
            Self::Organization(p) => Some(p.receipt_scope()),
            Self::Creation(p) => Some(p.receipt_scope()),
            _ => None,
        }
    }
    pub fn id(&self) -> &str {
        each!(self, p, p.id())
    }
    pub fn kind(&self) -> Option<RecordKind> {
        match self {
            Self::Organization(p) => Some(p.kind()),
            Self::Creation(p) => Some(p.kind()),
            Self::Research(p) => Some(p.kind()),
            Self::Lifecycle(p) => Some(p.kind()),
            Self::Relation(_) => None,
        }
    }
    pub fn target(&self) -> String {
        self.kind().map_or_else(
            || format!("relation:{}", self.id()),
            |kind| record_resource(kind, self.id()),
        )
    }
    pub fn allocations(&self) -> Vec<String> {
        each!(self, p, p.allocated_ids().to_vec())
    }
    pub fn scopes(&self) -> Vec<String> {
        each!(self, p, p.publication_scopes().to_vec())
    }
    pub async fn apply(&mut self, c: &mut PgConnection) -> Result<(), CoordinatorError> {
        each!(self, p, p.apply_in(c).await.map_err(failure))
    }
    pub async fn recheck(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), CoordinatorError> {
        each!(self, p, p.recheck_in(c, access).await.map_err(failure))
    }
}
