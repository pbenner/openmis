use super::super::{MutationError, database_error, locking};
use super::{LifecycleCommand, PlannedLifecycle, State, fingerprint, state};
use crate::openbis_7_0::records::RecordKind;
use openmis_domain::entities::mutations::Change;
use sqlx::PgConnection;

fn selected(state: &State, kind: RecordKind) -> Vec<i64> {
    state
        .selection
        .members
        .iter()
        .filter(|(k, _)| *k == kind)
        .map(|(_, id)| *id)
        .collect()
}
impl PlannedLifecycle {
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied || fingerprint(&self.state, c, self.batch).await? != self.fingerprint {
            return Err(MutationError::Changed);
        }
        self.applied = true;
        let change = self.command.change();
        if matches!(change, Change::Archive | Change::Unarchive) {
            return Ok(());
        }
        if matches!(self.kind(), RecordKind::Spaces | RecordKind::Projects) {
            let key = *self
                .state
                .selection
                .roots
                .first()
                .ok_or(MutationError::Invalid)?;
            let changed = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {} WHERE id=$1",
                locking::table(key.0)
            )))
            .bind(key.1)
            .execute(&mut *c)
            .await
            .map_err(database_error)?
            .rows_affected();
            if changed != 1 {
                return Err(MutationError::Changed);
            }
            // Native FK actions remove scoped grants, clear users' default space,
            // and preserve the release's history reference behavior.
            self.post_grants = Some(
                super::transaction::context(c, &self.access, &self.actor)
                    .await?
                    .0
                    .grants,
            );
            self.fingerprint = fingerprint(&self.state, c, self.batch).await?;
            return Ok(());
        }
        let batch = self.batch.ok_or(MutationError::Invalid)?;
        if let LifecycleCommand::Delete { reason, .. } = &self.command {
            self.allocation
                .take()
                .ok_or(MutationError::Changed)?
                .consume_in(c)
                .await?;
            sqlx::query("INSERT INTO deletions(id,pers_id_registerer,reason) VALUES($1,$2,$3)")
                .bind(batch)
                .bind(self.actor_key)
                .bind(reason.as_str())
                .execute(&mut *c)
                .await
                .map_err(database_error)?;
        }
        let kinds = if change == Change::Restore {
            state::RESEARCH
        } else {
            [
                RecordKind::Datasets,
                RecordKind::Objects,
                RecordKind::Collections,
            ]
        };
        for kind in kinds {
            let ids = selected(&self.state, kind);
            if ids.is_empty() {
                continue;
            }
            let roots: Vec<_> = self
                .state
                .selection
                .roots
                .iter()
                .filter(|(k, _)| *k == kind)
                .map(|(_, id)| *id)
                .collect();
            let query = if change == Change::Delete {
                format!(
                    "UPDATE {} SET del_id=$2,orig_del=CASE WHEN id=ANY($4) THEN $2 ELSE NULL END,modification_timestamp=current_timestamp,pers_id_modifier=$3 WHERE id=ANY($1) AND del_id IS NULL",
                    locking::table(kind)
                )
            } else {
                format!(
                    "UPDATE {} SET del_id=NULL,orig_del=NULL,modification_timestamp=current_timestamp,pers_id_modifier=$3 WHERE id=ANY($1) AND del_id=$2 AND cardinality($4::bigint[])>=0",
                    locking::table(kind)
                )
            };
            let affected = sqlx::query(sqlx::AssertSqlSafe(query))
                .bind(&ids)
                .bind(batch)
                .bind(self.actor_key)
                .bind(&roots)
                .execute(&mut *c)
                .await
                .map_err(database_error)?
                .rows_affected();
            if affected != ids.len() as u64 {
                return Err(MutationError::Changed);
            }
        }
        for (kind, table, parent, child) in [
            (
                RecordKind::Objects,
                "sample_relationships_all",
                "sample_id_parent",
                "sample_id_child",
            ),
            (
                RecordKind::Datasets,
                "data_set_relationships_all",
                "data_id_parent",
                "data_id_child",
            ),
        ] {
            if change == Change::Delete {
                sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {table} SET del_id=$2,pers_id_author=$3 WHERE del_id IS NULL AND ({parent}=ANY($1) OR {child}=ANY($1))")))
                    .bind(selected(&self.state,kind)).bind(batch).bind(self.actor_key).execute(&mut *c).await.map_err(database_error)?;
            } else {
                // Native triggers transfer an edge to another still-deleted
                // endpoint's batch instead of reviving it prematurely.
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "UPDATE {table} SET del_id=NULL WHERE del_id=$1"
                )))
                .bind(batch)
                .execute(&mut *c)
                .await
                .map_err(database_error)?;
            }
        }
        if change == Change::Delete {
            sqlx::query("UPDATE metaproject_assignments_all SET del_id=$4 WHERE del_id IS NULL AND (expe_id=ANY($1) OR samp_id=ANY($2) OR data_id=ANY($3))")
                .bind(selected(&self.state,RecordKind::Collections)).bind(selected(&self.state,RecordKind::Objects)).bind(selected(&self.state,RecordKind::Datasets)).bind(batch)
                .execute(&mut *c).await.map_err(database_error)?;
        } else {
            sqlx::query("UPDATE metaproject_assignments_all SET del_id=NULL WHERE del_id=$1")
                .bind(batch)
                .execute(&mut *c)
                .await
                .map_err(database_error)?;
            if sqlx::query("DELETE FROM deletions WHERE id=$1")
                .bind(batch)
                .execute(&mut *c)
                .await
                .map_err(database_error)?
                .rows_affected()
                != 1
            {
                return Err(MutationError::Changed);
            }
        }
        for kind in [
            RecordKind::Projects,
            RecordKind::Collections,
            RecordKind::Objects,
            RecordKind::Datasets,
        ] {
            let ids: Vec<_> = self
                .state
                .touched
                .iter()
                .filter(|(k, _)| *k == kind)
                .map(|(_, id)| *id)
                .collect();
            if ids.is_empty() {
                continue;
            }
            let live = if kind == RecordKind::Projects {
                ""
            } else {
                " AND del_id IS NULL"
            };
            sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {} SET modification_timestamp=current_timestamp,pers_id_modifier=$2 WHERE id=ANY($1){live}",locking::table(kind))))
                .bind(ids).bind(self.actor_key).execute(&mut *c).await.map_err(database_error)?;
        }
        self.fingerprint = fingerprint(&self.state, c, self.batch).await?;
        Ok(())
    }
}
