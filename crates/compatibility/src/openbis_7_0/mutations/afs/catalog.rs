use super::*;
use crate::openbis_7_0::datasets::dataset_in;
use openmis_domain::entities::dataset::{ArchivingStatus, Storage};
use sqlx::Row;

pub(super) async fn collection(
    c: &mut PgConnection,
    object: i64,
) -> Result<Option<String>, MutationError> {
    sqlx::query_scalar("SELECT e.perm_id FROM samples_all s LEFT JOIN experiments_all e ON e.id=s.expe_id WHERE s.id=$1").bind(object).fetch_one(c).await.map_err(database_error)
}
pub(super) async fn access(
    c: &mut PgConnection,
    head: &Head,
    mode: AfsAccess,
) -> Result<(), MutationError> {
    let sql = sqlx::AssertSqlSafe(format!(
        "SELECT del_id IS NOT NULL,immutable_data_timestamp IS NOT NULL FROM {} WHERE id=$1",
        locking::table(head.kind)
    ));
    let (deleted, immutable): (bool, bool) = sqlx::query_as(sql)
        .bind(head.technical_id)
        .fetch_one(c)
        .await
        .map_err(database_error)?;
    if deleted {
        return Err(MutationError::NotFound);
    }
    if mode == AfsAccess::Write && immutable {
        return Err(MutationError::Protected);
    }
    Ok(())
}
pub(super) async fn can_attach(c: &mut PgConnection, head: &Head) -> Result<(), MutationError> {
    let sql = sqlx::AssertSqlSafe(format!(
        "SELECT del_id IS NOT NULL,frozen_for_data FROM {} WHERE id=$1",
        locking::table(head.kind)
    ));
    let (deleted, frozen): (bool, bool) = sqlx::query_as(sql)
        .bind(head.technical_id)
        .fetch_one(c)
        .await
        .map_err(database_error)?;
    if deleted {
        return Err(MutationError::NotFound);
    }
    if frozen {
        return Err(MutationError::Protected);
    }
    Ok(())
}
pub(super) async fn owners(
    c: &mut PgConnection,
    heads: &[Head],
) -> Result<Vec<Value>, MutationError> {
    let mut result = Vec::new();
    for head in heads {
        // A bounded placement/lifecycle stamp; arbitrary metadata and full-text
        // documents do not need to be copied into an operational plan.
        let placement = if head.kind == RecordKind::Objects {
            "space_id,proj_id,expe_id"
        } else {
            "proj_id"
        };
        let sql = sqlx::AssertSqlSafe(format!(
            "SELECT jsonb_build_array(id,perm_id,{placement},del_id,immutable_data_timestamp,frozen_for_data,pers_id_modifier,modification_timestamp,xmin::text) FROM {} WHERE id=$1",
            locking::table(head.kind)
        ));
        result.push(
            sqlx::query_scalar(sql)
                .bind(head.technical_id)
                .fetch_one(&mut *c)
                .await
                .map_err(database_error)?,
        );
    }
    Ok(result)
}
pub(super) async fn snapshot(
    c: &mut PgConnection,
    owner: &str,
) -> Result<Option<Value>, MutationError> {
    let bytes: Option<i64> = sqlx::query_scalar("SELECT (pg_column_size(d)+coalesce(pg_column_size(e),0))::bigint FROM data_all d LEFT JOIN external_data e ON e.id=d.id WHERE d.code=$1").bind(owner).fetch_optional(&mut *c).await.map_err(database_error)?;
    if bytes.is_some_and(|v| v > 8_388_608) {
        return Err(MutationError::Unsupported);
    }
    sqlx::query_scalar("SELECT jsonb_build_object('dataset',to_jsonb(d),'physical',to_jsonb(e)) FROM data_all d LEFT JOIN external_data e ON e.id=d.id WHERE d.code=$1").bind(owner).fetch_optional(c).await.map_err(database_error)
}
pub(super) async fn existing(
    c: &mut PgConnection,
    head: &Head,
    heads: &[Head],
    bindings: &StoreBindings,
) -> Result<Option<CommittedLocation>, MutationError> {
    let key: Option<i64> =
        sqlx::query_scalar("SELECT id FROM data_all WHERE code=$1 FOR SHARE NOWAIT")
            .bind(&head.id)
            .fetch_optional(&mut *c)
            .await
            .map_err(database_error)?;
    let Some(key) = key else {
        return Ok(None);
    };
    sqlx::query("SELECT id FROM external_data WHERE id=$1 FOR SHARE NOWAIT")
        .bind(key)
        .fetch_all(&mut *c)
        .await
        .map_err(database_error)?;
    read_existing(c, head, heads, bindings).await
}
/// No row locks, sequence access or registration. The caller supplies one native
/// repeatable-read snapshot and surrounds external reads with publication checks.
pub(super) async fn read_existing(
    c: &mut PgConnection,
    head: &Head,
    heads: &[Head],
    bindings: &StoreBindings,
) -> Result<Option<CommittedLocation>, MutationError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_all WHERE code=$1)")
        .bind(&head.id)
        .fetch_one(&mut *c)
        .await
        .map_err(database_error)?;
    if !exists {
        return Ok(None);
    }
    snapshot(c, &head.id).await?;
    let record = dataset_in(c, &head.id)
        .await
        .map_err(|_| MutationError::Unsupported)?
        .ok_or(MutationError::Changed)?;
    let dataset = record.entity;
    let object = (head.kind == RecordKind::Objects).then_some(&head.id);
    let collection = heads
        .iter()
        .find(|h| h.kind == RecordKind::Collections)
        .map(|h| &h.id);
    if !dataset.afs_data
        || dataset.type_code != "FILES"
        || !record.scope.is_internal
        || dataset.owner.object.as_ref() != object
        || dataset.owner.collection.as_ref() != collection
        || dataset.deletion.deletion_id.is_some()
    {
        return Err(MutationError::Unsupported);
    }
    let Storage::Physical(physical) = dataset.storage else {
        return Err(MutationError::Unsupported);
    };
    if physical.status != ArchivingStatus::Available || physical.locator_type != "RELATIVE_LOCATION"
    {
        return Err(MutationError::Unsupported);
    }
    let location = bindings
        .resolve(NativeLocation {
            store_code: &dataset.data_store.code,
            store_uuid: &dataset.data_store.uuid,
            share: physical
                .share_id
                .as_deref()
                .ok_or(MutationError::Unsupported)?,
            dataset: &head.id,
            location: &physical.location,
        })
        .map_err(|_| MutationError::Unsupported)?;
    Ok(Some(location))
}
pub(super) struct Registration {
    pub location: String,
    share: String,
    object: Option<i64>,
    collection: Option<i64>,
    type_key: i64,
    store: i64,
    locator: i64,
    format: i64,
}
impl Registration {
    pub async fn prepare(
        c: &mut PgConnection,
        owner: &str,
        object: Option<i64>,
        collection: Option<i64>,
        incoming: &AfsIncoming,
    ) -> Result<Self, MutationError> {
        let row = sqlx::query("SELECT t.id AS type_key,s.id AS store,l.id AS locator,f.id AS format FROM data_set_types t CROSS JOIN data_stores s CROSS JOIN locator_types l JOIN controlled_vocabulary_terms f ON f.code='PROPRIETARY' JOIN controlled_vocabularies v ON v.id=f.covo_id AND v.code='STORAGE_FORMAT' WHERE t.code='FILES' AND t.is_managed_internally AND s.code=$1 AND s.uuid=$2 AND l.code='RELATIVE_LOCATION' AND NOT EXISTS(SELECT 1 FROM data_set_type_property_types a WHERE a.dsty_id=t.id)")
            .bind(&incoming.store_code).bind(&incoming.store_uuid).fetch_optional(c).await.map_err(database_error)?.ok_or(MutationError::Unsupported)?;
        // The native AFS observer supplies no properties. A changed FILES
        // definition needs its own verified validation/default behavior.
        Ok(Self {
            location: initial_location(&incoming.store_uuid, owner)
                .map_err(|_| MutationError::Invalid)?,
            share: incoming.share.clone(),
            object,
            collection,
            type_key: row.get("type_key"),
            store: row.get("store"),
            locator: row.get("locator"),
            format: row.get("format"),
        })
    }
    pub async fn apply(
        &self,
        c: &mut PgConnection,
        key: i64,
        owner: &str,
        actor: i64,
        heads: &[Head],
    ) -> Result<(), MutationError> {
        sqlx::query("INSERT INTO data_all(id,code,data_set_kind,dsty_id,dast_id,samp_id,expe_id,is_valid,is_derived,afs_data,access_timestamp,pers_id_registerer,pers_id_modifier,version) VALUES($1,$2,'PHYSICAL',$3,$4,$5,$6,false,true,true,date_trunc('milliseconds',clock_timestamp()),$7,$7,1)")
            .bind(key).bind(owner).bind(self.type_key).bind(self.store).bind(self.object).bind(self.collection).bind(actor).execute(&mut *c).await.map_err(database_error)?;
        sqlx::query("INSERT INTO external_data(id,size,status,loty_id,location,share_id,h5_folders,h5ar_folders,speed_hint,is_complete,cvte_id_store,cvte_id_stor_fmt,present_in_archive,archiving_requested,storage_confirmation,unarchiving_requested) VALUES($1,NULL,'AVAILABLE',$2,$3,$4,false,false,-50,'U',NULL,$5,false,false,true,false)")
            .bind(key).bind(self.locator).bind(&self.location).bind(&self.share).bind(self.format).execute(&mut *c).await.map_err(database_error)?;
        // Native registration touches the owner and (for an assigned object)
        // its collection. Later AFS operations must not repeat these updates.
        for head in heads {
            let sql = sqlx::AssertSqlSafe(format!(
                "UPDATE {} SET modification_timestamp=current_timestamp,pers_id_modifier=$2 WHERE id=$1",
                locking::table(head.kind)
            ));
            if sqlx::query(sql)
                .bind(head.technical_id)
                .bind(actor)
                .execute(&mut *c)
                .await
                .map_err(database_error)?
                .rows_affected()
                != 1
            {
                return Err(MutationError::Changed);
            }
        }
        Ok(())
    }
}
