use super::*;
impl PlannedCreation {
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        self.applied = true;
        for sequence in self.sequences.take().ok_or(MutationError::Changed)? {
            sequence.consume_in(c).await?;
        }
        match self.command.kind.entity_kind() {
            EntityKind::Collection => {
                sqlx::query("INSERT INTO experiments_all(id,perm_id,code,exty_id,proj_id,pers_id_registerer,pers_id_modifier,meta_data) VALUES($1,$2,$3,$4,$5,$6,$6,$7::text::jsonb)").bind(self.key).bind(&self.id).bind(&self.code).bind(self.type_key).bind(self.target.project).bind(self.actor_key).bind(&self.metadata).execute(&mut *c).await.map_err(database_error)?;
            }
            EntityKind::Object => {
                let identifier = format!("{}{}", self.target.identifier_prefix, self.code);
                if identifier.chars().count() > 404 {
                    return Err(MutationError::Invalid);
                }
                sqlx::query("INSERT INTO samples_all(id,perm_id,code,saty_id,space_id,proj_id,expe_id,samp_id_part_of,sample_identifier,pers_id_registerer,pers_id_modifier,meta_data,version) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10,$11::text::jsonb,$12)").bind(self.key).bind(&self.id).bind(&self.code).bind(self.type_key).bind(self.target.space).bind(self.target.project).bind(self.target.collection).bind(self.target.container).bind(identifier).bind(self.actor_key).bind(&self.metadata).bind(i32::from(self.target.container.is_some())).execute(&mut *c).await.map_err(database_error)?;
            }
            EntityKind::Dataset => {
                sqlx::query("INSERT INTO data_all(id,code,data_set_kind,dsty_id,dast_id,samp_id,expe_id,is_valid,is_derived,afs_data,access_timestamp,pers_id_registerer,pers_id_modifier,meta_data) VALUES($1,$2,$3,$4,$5,$6,$7,false,$8,false,date_trunc('milliseconds',clock_timestamp()),$9,$9,$10::text::jsonb)").bind(self.key).bind(&self.code).bind(if self.physical.is_some() { "PHYSICAL" } else { "CONTAINER" }).bind(self.type_key).bind(self.target.store).bind(self.target.object).bind(self.target.collection).bind(self.physical.is_none()).bind(self.actor_key).bind(&self.metadata).execute(&mut *c).await.map_err(database_error)?;
                if let Some(physical) = &self.physical {
                    physical.apply(c, self.key).await?;
                }
            }
        }
        self.properties.apply_in(c).await?;
        for (kind, key, _) in &self.target.touched {
            let sql = sqlx::AssertSqlSafe(format!(
                "UPDATE {} SET modification_timestamp=current_timestamp,pers_id_modifier=$2 WHERE id=$1",
                locking::table(*kind)
            ));
            if sqlx::query(sql)
                .bind(key)
                .bind(self.actor_key)
                .execute(&mut *c)
                .await
                .map_err(database_error)?
                .rows_affected()
                != 1
            {
                return Err(MutationError::Changed);
            }
        }
        let head = query::head(c, self.kind(), &self.id)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Changed)?;
        self.applied_revision = Some(read(c, &head).await?.revision().into());
        Ok(())
    }
}
