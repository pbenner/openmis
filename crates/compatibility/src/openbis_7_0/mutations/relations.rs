//! Trusted coordinator primitives for native property and provenance edges.
mod provenance;
use super::{
    MutationError, PlannedResearch, ResearchUpdate, ResearchWriter, locking, research, transaction,
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    definitions::entity_type_in,
    records::{ReadBarrier, ReadError, ReadSettings, RecordReader, query as records},
    relations::{NativeRelationKey, RelationReader, query},
};
use openmis_domain::{
    entities::{
        mutations::{Change, authorize_change},
        values::Multiplicity,
    },
    relations::{RelationInput, RelationKind, RelationViolation, semantic_edit},
};
use sqlx::{PgConnection, PgPool};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub enum RelationCommand {
    Create(RelationInput),
    Remove {
        id: String,
        expected_revision: String,
    },
}
pub struct RelationWriter<B> {
    access: AccessDirectory,
    records: RecordReader<B>,
    reader: RelationReader<B>,
    research: ResearchWriter<B>,
}
enum Plan {
    Semantic(Box<PlannedResearch>),
    Provenance(Box<provenance::Plan>),
}
pub struct PlannedRelation {
    id: String,
    allocations: Vec<String>,
    scopes: Vec<String>,
    plan: Plan,
}
struct RevisionCheck<'a, B> {
    reader: &'a RelationReader<B>,
    id: &'a str,
    expected: &'a str,
}
impl<B: ReadBarrier> RevisionCheck<'_, B> {
    async fn check(
        self,
        c: &mut PgConnection,
        actor: &str,
        edge: &RelationInput,
    ) -> Result<(), MutationError> {
        let current = self
            .reader
            .transaction_relation(c, actor, self.id)
            .await
            .map_err(read_error)?;
        if current.edge != *edge || current.revision != self.expected {
            return Err(MutationError::Precondition);
        }
        Ok(())
    }
}
impl<B: ReadBarrier + Clone> RelationWriter<B> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            records: RecordReader::new(pool.clone(), access.clone(), barrier.clone(), settings)?,
            reader: RelationReader::new(pool.clone(), access.clone(), barrier.clone(), settings)?,
            research: ResearchWriter::new(
                access.clone(),
                RecordReader::new(pool, access.clone(), barrier, settings)?,
            ),
            access,
        })
    }
}
impl<B: ReadBarrier> RelationWriter<B> {
    pub async fn validate_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        command: RelationCommand,
    ) -> Result<PlannedRelation, MutationError> {
        transaction::lock_access(c, false).await?;
        locking::definitions(c).await?;
        transaction::context(c, &self.access, actor).await?;
        let (edge, removed) = match command {
            RelationCommand::Create(edge) => {
                edge.validate_shape().map_err(violation)?;
                (edge, None)
            }
            RelationCommand::Remove {
                id,
                expected_revision,
            } => {
                if expected_revision.is_empty() || expected_revision.len() > 256 {
                    return Err(MutationError::Precondition);
                }
                let relation = self
                    .reader
                    .transaction_relation(c, actor, &id)
                    .await
                    .map_err(read_error)?;
                (relation.edge, Some((id, expected_revision)))
            }
        };
        if edge.kind == RelationKind::SemanticReference {
            self.semantic(c, actor, edge, removed).await
        } else {
            let precondition = removed.as_ref().map(|(id, expected)| RevisionCheck {
                reader: &self.reader,
                id,
                expected,
            });
            let plan = provenance::Plan::prepare(
                c,
                &self.access,
                actor,
                &edge,
                removed.is_none(),
                precondition,
            )
            .await?;
            let id = plan.key().encode().map_err(read_error)?;
            if let Some((removed, _)) = removed
                && id != removed
            {
                return Err(MutationError::Changed);
            }
            let mut allocations = plan.allocated_ids();
            if plan.creates() {
                allocations.push(id.clone());
            }
            Ok(PlannedRelation {
                id,
                allocations,
                scopes: plan.publication_scopes(),
                plan: Plan::Provenance(Box::new(plan)),
            })
        }
    }
    async fn semantic(
        &self,
        c: &mut PgConnection,
        actor: &str,
        edge: RelationInput,
        removed: Option<(String, String)>,
    ) -> Result<PlannedRelation, MutationError> {
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        let kind = query::record_kind(edge.source.kind);
        let source = locking::visible(c, &context, now, kind, &edge.source.id).await?;
        authorize_change(
            &context,
            research::record_class(edge.source.kind),
            Change::Update,
            &source.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        let mut identities: BTreeSet<_> = records::dependencies(c, &source)
            .await
            .map_err(read_error)?
            .into_iter()
            .collect();
        identities.extend([
            (kind, edge.source.id.clone()),
            (query::record_kind(edge.target.kind), edge.target.id.clone()),
        ]);
        let heads = locking::records(
            c,
            &context,
            now,
            &identities,
            &BTreeSet::from([(kind, edge.source.id.clone())]),
        )
        .await?;
        if let Some((id, expected)) = &removed {
            RevisionCheck {
                reader: &self.reader,
                id,
                expected,
            }
            .check(c, actor, &edge)
            .await?;
        }
        let target = heads
            .iter()
            .find(|h| h.kind == query::record_kind(edge.target.kind) && h.id == edge.target.id)
            .ok_or(MutationError::Changed)?;
        let current = self
            .records
            .transaction_record(c, actor, kind, &edge.source.id)
            .await
            .map_err(read_error)?;
        let head = records::head(c, kind, &edge.source.id)
            .await
            .map_err(read_error)?
            .ok_or(MutationError::NotFound)?;
        let type_code = head
            .type_code
            .as_deref()
            .ok_or(MutationError::Unsupported)?;
        if records::definition_bytes(c, kind, type_code)
            .await
            .map_err(read_error)?
            > 8_388_608
        {
            return Err(MutationError::Invalid);
        }
        let definition = entity_type_in(c, edge.source.kind, type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Unsupported)?;
        let property = edge.property_code.as_ref().ok_or(MutationError::Invalid)?;
        let assignment = definition
            .entity
            .assignments
            .iter()
            .find(|a| &a.definition.code == property && a.definition.datatype == "SAMPLE")
            .ok_or(MutationError::Invalid)?;
        let add = removed.is_none();
        let values = research::record_properties(&current)?;
        let changed = semantic_edit(
            values.get(property),
            if assignment.definition.multivalued {
                Multiplicity::UnorderedSet
            } else {
                Multiplicity::Single
            },
            &edge.target.id,
            add,
        )
        .map_err(violation)?;
        let plan = self
            .research
            .update_in(
                c,
                actor,
                ResearchUpdate {
                    kind: edge.source.kind,
                    id: edge.source.id.clone(),
                    expected_revision: current.revision().into(),
                    properties: BTreeMap::from([(property.clone(), changed)]),
                    metadata: None,
                    movement: None,
                },
            )
            .await?;
        let id = match removed {
            Some((id, _)) => id,
            None => NativeRelationKey::Semantic {
                owner: edge.source.kind,
                property: plan.reference_key(assignment.id, target.technical_id)?,
            }
            .encode()
            .map_err(read_error)?,
        };
        let mut allocations = plan.allocated_ids().to_vec();
        if add {
            allocations.push(id.clone());
        }
        Ok(PlannedRelation {
            id,
            allocations,
            scopes: plan.publication_scopes().to_vec(),
            plan: Plan::Semantic(Box::new(plan)),
        })
    }
}
impl PlannedRelation {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocations
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        match &mut self.plan {
            Plan::Semantic(p) => p.apply_in(c).await,
            Plan::Provenance(p) => p.apply_in(c).await,
        }
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        match &self.plan {
            Plan::Semantic(p) => p.recheck_in(c, access).await,
            Plan::Provenance(p) => p.recheck_in(c, access).await,
        }
    }
}
fn read_error(error: ReadError) -> MutationError {
    match error {
        ReadError::NotFound => MutationError::NotFound,
        ReadError::Invalid => MutationError::Invalid,
        _ => MutationError::Unavailable,
    }
}
fn violation(error: RelationViolation) -> MutationError {
    match error {
        RelationViolation::AlreadyExists | RelationViolation::Cardinality => {
            MutationError::Conflict
        }
        RelationViolation::NotFound => MutationError::NotFound,
        _ => MutationError::Invalid,
    }
}
