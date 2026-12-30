use super::*;

/// Configured incoming share and verified complete payload size. Native store
/// UUID, locator and storage-format identities are rechecked under native locks.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicalRegistration {
    pub store_uuid: String,
    pub share: String,
    pub size_bytes: u64,
}
impl PhysicalRegistration {
    /// Read-only recovery check of the physical catalog projection observed in
    /// the pinned DSS upload fixture. It never repairs or recreates native rows.
    pub async fn verify_in(
        &self,
        c: &mut PgConnection,
        code: &str,
        datastore: &str,
        location: &str,
        committed: bool,
    ) -> Result<bool, MutationError> {
        if !committed {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_all WHERE code=$1)")
                    .bind(code)
                    .fetch_one(c)
                    .await
                    .map_err(database_error)?;
            return Ok(!exists);
        }
        let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_all d JOIN external_data e ON e.id=d.id JOIN data_stores s ON s.id=d.dast_id JOIN locator_types l ON l.id=e.loty_id JOIN controlled_vocabulary_terms f ON f.id=e.cvte_id_stor_fmt JOIN controlled_vocabularies v ON v.id=f.covo_id WHERE d.code=$1 AND s.code=$2 AND s.uuid=$3 AND e.share_id=$4 AND e.location=$5 AND e.size=$6 AND d.data_set_kind='PHYSICAL' AND NOT d.afs_data AND NOT d.is_derived AND NOT d.is_valid AND d.version=0 AND d.del_id IS NULL AND e.status='AVAILABLE' AND l.code='RELATIVE_LOCATION' AND v.code='STORAGE_FORMAT' AND f.code='PROPRIETARY' AND NOT e.h5_folders AND e.h5ar_folders AND e.speed_hint=-50 AND e.is_complete='U' AND e.cvte_id_store IS NULL AND NOT e.present_in_archive AND NOT e.archiving_requested AND e.storage_confirmation AND NOT e.unarchiving_requested)")
            .bind(code).bind(datastore).bind(&self.store_uuid).bind(&self.share).bind(location)
            .bind(i64::try_from(self.size_bytes).map_err(|_| MutationError::Invalid)?)
            .fetch_one(c).await.map_err(database_error)?;
        Ok(valid)
    }
}
pub(super) struct PlannedPhysical {
    pub location: String,
    share: String,
    size: i64,
    locator: i64,
    format: i64,
}
impl PlannedPhysical {
    pub async fn prepare(
        c: &mut PgConnection,
        input: &PhysicalRegistration,
        store: i64,
        code: &str,
    ) -> Result<Self, MutationError> {
        if input.share.is_empty()
            || input.share.len() > 255
            || input.share.contains(['/', '\\'])
            || matches!(input.share.as_str(), "." | "..")
            || input.share.chars().any(char::is_control)
        {
            return Err(MutationError::Invalid);
        }
        let size = i64::try_from(input.size_bytes).map_err(|_| MutationError::Invalid)?;
        // Native dictionary rows are normally static. Retain their identity if
        // an operator edits catalogs while this registration is preparing.
        sqlx::query("LOCK TABLE locator_types,controlled_vocabularies,controlled_vocabulary_terms IN SHARE MODE NOWAIT")
            .execute(&mut *c).await.map_err(database_error)?;
        let row = sqlx::query("SELECT l.id AS locator,f.id AS format FROM data_stores s CROSS JOIN locator_types l JOIN controlled_vocabulary_terms f ON f.code='PROPRIETARY' JOIN controlled_vocabularies v ON v.id=f.covo_id AND v.code='STORAGE_FORMAT' WHERE s.id=$1 AND s.uuid=$2 AND l.code='RELATIVE_LOCATION'")
            .bind(store).bind(&input.store_uuid).fetch_optional(c).await.map_err(database_error)?.ok_or(MutationError::Unsupported)?;
        Ok(Self {
            location: crate::openbis_7_0::afs::initial_location(&input.store_uuid, code)
                .map_err(|_| MutationError::Invalid)?,
            share: input.share.clone(),
            size,
            locator: row.get("locator"),
            format: row.get("format"),
        })
    }
    pub async fn apply(&self, c: &mut PgConnection, key: i64) -> Result<(), MutationError> {
        // Pinned native DSS observations: ordinary uploaded physical data is
        // not derived/AFS data, has confirmed available storage and h5ar support.
        sqlx::query("INSERT INTO external_data(id,size,status,loty_id,location,share_id,h5_folders,h5ar_folders,speed_hint,is_complete,cvte_id_store,cvte_id_stor_fmt,present_in_archive,archiving_requested,storage_confirmation,unarchiving_requested) VALUES($1,$2,'AVAILABLE',$3,$4,$5,false,true,-50,'U',NULL,$6,false,false,true,false)")
            .bind(key).bind(self.size).bind(self.locator).bind(&self.location).bind(&self.share).bind(self.format).execute(c).await.map_err(database_error)?;
        Ok(())
    }
}
