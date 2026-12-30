mod state;
use super::{
    super::{
        MutationError, database_error,
        identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
        locking, research,
        transaction::{self, TransactionSeal},
    },
    RevisionCheck, read_error,
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    records::{query as records, query_resource, record_resource},
    relations::{NativeRelationKey, query},
};
use openmis_domain::{metadata::definitions::EntityKind, relations::RelationInput};
use sqlx::{PgConnection, Row};
use state::{Ends, Flags, Tables};
use std::collections::BTreeSet;

pub(super) struct Plan {
    edge: RelationInput,
    actor: String,
    actor_key: i64,
    ends: Ends,
    flags: Flags,
    relationship: i64,
    key: NativeRelationKey,
    sequence: Option<SequencePreview>,
    before: Option<query::RowData>,
    after: Option<query::RowData>,
    seal: TransactionSeal,
    create: bool,
    applied: bool,
}
impl Plan {
    pub async fn prepare<B: crate::openbis_7_0::records::ReadBarrier>(
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        edge: &RelationInput,
        create: bool,
        precondition: Option<RevisionCheck<'_, B>>,
    ) -> Result<Self, MutationError> {
        edge.validate_shape().map_err(super::violation)?;
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(MutationError::Invalid)?;
        let (context, now) = transaction::context(c, access, actor).await?;
        let kind = query::record_kind(edge.source.kind);
        let parent = locking::visible(c, &context, now, kind, &edge.source.id).await?;
        let child = locking::visible(c, &context, now, kind, &edge.target.id).await?;
        state::authorize(&context, now, edge.source.kind, &parent, &child)?;
        let table = Tables::for_kind(edge.source.kind)?;
        // Exclude all edge DML, including future deletion/restore operations,
        // while checking reachability. Pair locks alone permit concurrent cycles.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "LOCK TABLE {} IN SHARE ROW EXCLUSIVE MODE NOWAIT",
            table.relations
        )))
        .execute(&mut *c)
        .await
        .map_err(database_error)?;
        sqlx::query("LOCK TABLE relationship_types IN SHARE MODE NOWAIT")
            .execute(&mut *c)
            .await
            .map_err(database_error)?;
        let relationship: Option<(i64, bool)> = sqlx::query_as(
            "SELECT id,is_managed_internally FROM relationship_types WHERE code='PARENT_CHILD'",
        )
        .fetch_optional(&mut *c)
        .await
        .map_err(database_error)?;
        let relationship = relationship
            .filter(|(_, internal)| *internal)
            .ok_or(MutationError::Unsupported)?
            .0;
        let exclusive = BTreeSet::from([(kind, parent.id.clone()), (kind, child.id.clone())]);
        let mut identities = exclusive.clone();
        for head in [&parent, &child] {
            identities.extend(records::dependencies(c, head).await.map_err(read_error)?);
        }
        locking::records(c, &context, now, &identities, &exclusive).await?;
        for head in [&parent, &child] {
            if records::head(c, kind, &head.id)
                .await
                .map_err(read_error)?
                .as_ref()
                != Some(head)
                || records::dependencies(c, head)
                    .await
                    .map_err(read_error)?
                    .iter()
                    .any(|d| !identities.contains(d))
            {
                return Err(MutationError::Changed);
            }
        }
        if let Some(precondition) = precondition {
            precondition.check(c, actor, edge).await?;
        }
        let ends = Ends::capture(c, access, actor, edge.source.kind, parent, child).await?;
        let flags = state::flags(c, &ends, table).await?;
        let existing=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {},del_id IS NOT NULL AS deleted FROM {} WHERE {}=$1 AND {}=$2 AND relationship_id=$3",if edge.source.kind==EntityKind::Object{"id"}else{"0::bigint AS id"},table.relations,table.parent,table.child)))
            .bind(ends.parent.head.technical_id).bind(ends.child.head.technical_id).bind(relationship).fetch_optional(&mut *c).await.map_err(database_error)?;
        if create && existing.is_some() {
            return Err(MutationError::Conflict);
        }
        if !create
            && existing
                .as_ref()
                .is_none_or(|r| r.get::<bool, _>("deleted"))
        {
            return Err(MutationError::NotFound);
        }
        if create {
            state::acyclic(
                c,
                table,
                relationship,
                ends.parent.head.technical_id,
                ends.child.head.technical_id,
            )
            .await?;
        }
        let sequence = if create && edge.source.kind == EntityKind::Object {
            Some(preview_sequence_in(c, NativeSequence::ObjectRelation, 1).await?)
        } else {
            None
        };
        let key = if edge.source.kind == EntityKind::Object {
            NativeRelationKey::ObjectProvenance(if let Some(s) = &sequence {
                s.values()[0]
            } else {
                existing.as_ref().ok_or(MutationError::NotFound)?.get("id")
            })
        } else {
            NativeRelationKey::DatasetProvenance {
                parent: ends.parent.head.technical_id,
                child: ends.child.head.technical_id,
                relationship,
            }
        };
        let before = query::rows(c, None, None, Some(key), 1)
            .await
            .map_err(read_error)?
            .pop();
        if before.is_some() == create {
            return Err(MutationError::Changed);
        }
        let seal = TransactionSeal::capture(c).await?;
        Ok(Self {
            edge: edge.clone(),
            actor: actor.into(),
            actor_key,
            ends,
            flags,
            relationship,
            key,
            sequence,
            before,
            after: None,
            seal,
            create,
            applied: false,
        })
    }
    pub fn key(&self) -> NativeRelationKey {
        self.key
    }
    pub fn creates(&self) -> bool {
        self.create
    }
    pub fn allocated_ids(&self) -> Vec<String> {
        self.sequence
            .as_ref()
            .map(|s| {
                s.values()
                    .iter()
                    .map(|n| format!("{}:{n}", NativeSequence::ObjectRelation.name()))
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn publication_scopes(&self) -> Vec<String> {
        let kind = query::record_kind(self.edge.source.kind);
        let mut scopes = vec![
            query_resource(kind),
            record_resource(kind, &self.edge.source.id),
            record_resource(kind, &self.edge.target.id),
        ];
        scopes.sort();
        scopes.dedup();
        scopes
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        self.ends.check_rows(c).await?;
        if query::rows(c, None, None, Some(self.key), 1)
            .await
            .map_err(read_error)?
            .pop()
            != self.before
        {
            return Err(MutationError::Changed);
        }
        self.applied = true;
        if let Some(sequence) = self.sequence.take() {
            sequence.consume_in(c).await?;
        }
        let parent = self.ends.parent.head.technical_id;
        let child = self.ends.child.head.technical_id;
        let table = Tables::for_kind(self.edge.source.kind)?;
        let affected=if self.create {
            match self.key {
                NativeRelationKey::ObjectProvenance(id)=>sqlx::query("INSERT INTO sample_relationships_all(id,sample_id_parent,sample_id_child,relationship_id,pers_id_author,parent_frozen,child_frozen) VALUES($1,$2,$3,$4,$5,$6,$7)")
                    .bind(id).bind(parent).bind(child).bind(self.relationship).bind(self.actor_key).bind(self.flags.parent).bind(self.flags.child).execute(&mut *c).await,
                NativeRelationKey::DatasetProvenance{..}=>sqlx::query("INSERT INTO data_set_relationships_all(data_id_parent,data_id_child,relationship_id,pers_id_author,parent_frozen,child_frozen,cont_frozen,comp_frozen,modification_timestamp) VALUES($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp())")
                    .bind(parent).bind(child).bind(self.relationship).bind(self.actor_key).bind(self.flags.parent).bind(self.flags.child).bind(self.flags.container).bind(self.flags.component).execute(&mut *c).await,
                _=>return Err(MutationError::Invalid),
            }
        }else{
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {} WHERE {}=$1 AND {}=$2 AND relationship_id=$3 AND del_id IS NULL",table.relations,table.parent,table.child)))
                .bind(parent).bind(child).bind(self.relationship).execute(&mut *c).await
        }.map_err(database_error)?.rows_affected();
        if affected != 1 {
            return Err(MutationError::Changed);
        }
        let changed=sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {} SET modification_timestamp=current_timestamp,pers_id_modifier=$3 WHERE id IN ($1,$2)",table.records)))
            .bind(parent).bind(child).bind(self.actor_key).execute(&mut *c).await.map_err(database_error)?.rows_affected();
        if changed != 2 {
            return Err(MutationError::Changed);
        }
        self.ends.parent.revision = research::read(c, &self.ends.parent.head)
            .await?
            .revision()
            .into();
        self.ends.child.revision = research::read(c, &self.ends.child.head)
            .await?
            .revision()
            .into();
        self.after = query::rows(c, None, None, Some(self.key), 1)
            .await
            .map_err(read_error)?
            .pop();
        if self.after.is_some() != self.create
            || self.after.as_ref().is_some_and(|r| r.edge != self.edge)
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if !self.applied {
            return Err(MutationError::Changed);
        }
        self.ends
            .recheck(c, access, &self.actor, self.edge.source.kind)
            .await?;
        if self.create {
            state::acyclic(
                c,
                Tables::for_kind(self.edge.source.kind)?,
                self.relationship,
                self.ends.parent.head.technical_id,
                self.ends.child.head.technical_id,
            )
            .await?;
        }
        if state::flags(c, &self.ends, Tables::for_kind(self.edge.source.kind)?).await?
            != self.flags
            || query::rows(c, None, None, Some(self.key), 1)
                .await
                .map_err(read_error)?
                .pop()
                != self.after
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
