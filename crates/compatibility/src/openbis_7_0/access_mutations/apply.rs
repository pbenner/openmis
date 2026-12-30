use super::*;
use crate::openbis_7_0::mutations::database_error;
use sqlx::PgConnection;

impl PlannedAccess {
    async fn clock(c: &mut PgConnection) -> Result<i64, MutationError> {
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(c)
            .await
            .map_err(database_error)
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        let current = self
            .directory
            .current_in(c, &self.actor)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        if !same_context(&Some(self.actor_before.clone()), &current)
            || !self.actor_before.identity.valid_at(Self::clock(c).await?)
        {
            return Err(MutationError::Forbidden);
        }
        if let Some(before) = &self.before
            && get_in(c, self.kind(), &self.id).await?.as_ref() != Some(before)
        {
            return Err(MutationError::Changed);
        }
        for preview in self.sequences.drain(..) {
            preview.consume_in(c).await?;
        }
        let changed=match &self.command {
            AccessCommand::CreateIdentity{user_name,display_name,email}=>sqlx::query("INSERT INTO persons(id,user_id,first_name,last_name,email,is_active,pers_id_registerer) VALUES($1,$2,$3,NULL,$4,true,$5)").bind(self.key).bind(user_name).bind(display_name).bind(email).bind(self.actor_key).execute(&mut *c).await,
            AccessCommand::UpdateIdentity{display_name,active,email,..}=>sqlx::query("UPDATE persons SET first_name=CASE WHEN $2::text IS NULL THEN first_name ELSE $2 END,last_name=CASE WHEN $2::text IS NULL THEN last_name ELSE NULL END,is_active=coalesce($3,is_active),email=CASE WHEN $4 THEN $5 ELSE email END WHERE id::text=$1").bind(&self.id).bind(display_name).bind(active).bind(email.is_some()).bind(email.as_ref().and_then(|v|v.as_deref())).execute(&mut *c).await,
            AccessCommand::CreateGroup{code,description}=>sqlx::query("INSERT INTO authorization_groups(id,code,description,pers_id_registerer) VALUES($1,$2,$3,$4)").bind(self.key).bind(code).bind(description).bind(self.actor_key).execute(&mut *c).await,
            AccessCommand::UpdateGroup{description,..}=>sqlx::query("UPDATE authorization_groups SET modification_timestamp=CASE WHEN description IS DISTINCT FROM $2 THEN clock_timestamp() ELSE modification_timestamp END,description=$2 WHERE code=$1").bind(&self.id).bind(description).execute(&mut *c).await,
            AccessCommand::CreateMembership{..}=>sqlx::query("INSERT INTO authorization_group_persons(ag_id,pers_id) VALUES($1,$2)").bind(self.group).bind(self.person).execute(&mut *c).await,
            AccessCommand::CreateGrant{role,..}=>sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,project_id,pers_id_grantee,ag_id_grantee,pers_id_registerer) VALUES($1,$2,$3,$4,$5,$6,$7)").bind(self.key).bind(role_code(*role)).bind(if self.project.is_none(){self.space}else{None}).bind(self.project).bind(self.person).bind(self.group).bind(self.actor_key).execute(&mut *c).await,
            AccessCommand::Delete{kind:AccessKind::Identity,..}=>sqlx::query("DELETE FROM persons WHERE id::text=$1").bind(&self.id).execute(&mut *c).await,
            AccessCommand::Delete{kind:AccessKind::Membership,..}=>sqlx::query("DELETE FROM authorization_group_persons WHERE ag_id::text||':'||pers_id::text=$1").bind(&self.id).execute(&mut *c).await,
            AccessCommand::Delete{kind:AccessKind::Grant,..}=>sqlx::query("DELETE FROM role_assignments WHERE id::text=$1").bind(&self.id).execute(&mut *c).await,
            AccessCommand::Delete{kind:AccessKind::Group,..}=>{
                sqlx::query("INSERT INTO events(id,event_type,entity_type,identifiers,description,reason,pers_id_registerer) VALUES($1,'DELETION','AUTHORIZATION_GROUP',$2,$2,'OpenMIS group deletion',$3)").bind(self.event.ok_or(MutationError::Invalid)?).bind(&self.id).bind(self.actor_key).execute(&mut *c).await.map_err(database_error)?;
                sqlx::query("DELETE FROM authorization_groups WHERE code=$1").bind(&self.id).execute(&mut *c).await
            },
        }.map_err(database_error)?.rows_affected();
        if changed != 1 {
            return Err(MutationError::Changed);
        }
        self.after = get_in(c, self.kind(), &self.id).await?;
        if self.after.is_none() != matches!(self.command, AccessCommand::Delete { .. }) {
            return Err(MutationError::Changed);
        }
        self.actor_after = self
            .directory
            .current_in(c, &self.actor)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        self.applied = true;
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        directory: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if !self.applied || !self.actor_before.identity.valid_at(Self::clock(c).await?) {
            return Err(MutationError::Forbidden);
        }
        // The exclusive directory locks exclude concurrent revocation. A command
        // may deliberately revoke its own actor; compare its exact post-state
        // rather than undoing that authorized revocation during final validation.
        let actor = directory
            .current_in(c, &self.actor)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        if !same_context(&actor, &self.actor_after)
            || get_in(c, self.kind(), &self.id).await? != self.after
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
