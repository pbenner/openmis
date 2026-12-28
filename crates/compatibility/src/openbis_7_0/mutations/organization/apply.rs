use super::*;

impl PlannedOrganization {
    /// Trusted coordinator only, after durable intent has recorded all IDs/scopes.
    /// This consumes the allocation capability once; an error requires rollback.
    pub async fn apply_in(&mut self, connection: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(connection).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        for preview in self.sequences.take().ok_or(MutationError::Changed)? {
            preview.consume_in(connection).await?;
        }
        let moved = match &mut self.movement {
            Some(plan) => plan.apply_in(connection, self.actor_key).await?,
            None => false,
        };
        match &self.command {
            OrganizationCommand::CreateSpace { description, .. } => {
                sqlx::query("INSERT INTO spaces(id,code,description,pers_id_registerer) VALUES($1,$2,$3,$4)")
                    .bind(self.technical_id).bind(&self.id).bind(description).bind(self.actor_key)
                    .execute(&mut *connection).await.map_err(database_error)?;
                if let Some(grant) = self.grant_id {
                    sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,pers_id_grantee,pers_id_registerer) VALUES($1,'ADMIN',$2,$3,$3)")
                        .bind(grant).bind(self.technical_id).bind(self.actor_key)
                        .execute(&mut *connection).await.map_err(database_error)?;
                }
            }
            OrganizationCommand::CreateProject { description, .. } => {
                sqlx::query("INSERT INTO projects(id,perm_id,code,space_id,description,pers_id_registerer,pers_id_modifier,modification_timestamp,version) VALUES($1,$2,$3,$4,$5,$6,$6,current_timestamp,0)")
                    .bind(self.technical_id).bind(&self.id).bind(&self.target.code).bind(self.target.parent)
                    .bind(description).bind(self.actor_key).execute(&mut *connection).await.map_err(database_error)?;
            }
            OrganizationCommand::UpdateSpace { description, .. } => {
                // Native spaces have no separate modifier/time columns. A real
                // description change updates registration_timestamp, observed via
                // the pinned API; an equal description leaves the row untouched.
                sqlx::query("UPDATE spaces SET description=$2,registration_timestamp=current_timestamp WHERE id=$1 AND description IS DISTINCT FROM $2")
                    .bind(self.technical_id).bind(description).execute(&mut *connection).await.map_err(database_error)?;
            }
            OrganizationCommand::UpdateProject { description, .. } => {
                // Hibernate increments version only for a changed persistent
                // attribute. Native UpdateUtils also touches equal-value updates.
                sqlx::query("UPDATE projects SET version=version+CASE WHEN $5 OR ($4 AND description IS DISTINCT FROM $2) THEN 1 ELSE 0 END,description=CASE WHEN $4 THEN $2 ELSE description END,pers_id_modifier=$3,modification_timestamp=current_timestamp WHERE id=$1")
                    .bind(self.technical_id).bind(description.as_ref().and_then(|d| d.as_ref())).bind(self.actor_key).bind(description.is_some()).bind(moved)
                    .execute(&mut *connection).await.map_err(database_error)?;
            }
        }
        if let Some(plan) = &mut self.movement {
            plan.capture_in(connection).await?;
        }
        let head = query::head(connection, self.kind(), &self.id)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Changed)?;
        self.applied_revision = Some(
            query::record(connection, &head)
                .await
                .map_err(|_| MutationError::Unavailable)?
                .revision()
                .into(),
        );
        self.applied = true;
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        connection: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        if !self.applied {
            return Err(MutationError::Changed);
        }
        self.seal.check(connection).await?;
        let (context, now) = transaction::context(connection, access, &self.actor).await?;
        let head = locking::visible(connection, &context, now, self.kind(), &self.id).await?;
        let revision = query::record(connection, &head)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        if Some(revision.revision()) != self.applied_revision.as_deref() {
            return Err(MutationError::Changed);
        }
        if let Some(plan) = &self.movement {
            return plan
                .recheck_in(connection, &context, now, access, &self.actor)
                .await;
        }
        authorize_change(
            &context,
            self.command.kind(),
            self.command.change(),
            &self.target.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)
    }
}
