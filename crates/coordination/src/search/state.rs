use super::{Lease, Pending, Readiness, SearchError, Stamp};
use crate::control::ControlStore;
use sqlx::{PgConnection, Row};

// Installation is always locked before projection state, matching publication
// and handover lock order. No native read runs while these locks are retained.
pub(super) async fn owner(c: &mut PgConnection) -> Result<(String, i64, i64), SearchError> {
    let row = sqlx::query("SELECT i.id,i.epoch,i.active_family,i.mode,coalesce(g.revision,0) AS legacy_revision FROM openmis_control.installation i LEFT JOIN openmis_control.derived_search_generation g ON g.installation_id=i.id WHERE i.singleton FOR SHARE OF i")
        .fetch_optional(c).await?.ok_or(SearchError::Unavailable)?;
    if row.get::<&str, _>("active_family") != "openmis"
        || !matches!(row.get::<&str, _>("mode"), "enabled" | "blocked")
    {
        return Err(SearchError::Unavailable);
    }
    Ok((row.get("id"), row.get("epoch"), row.get("legacy_revision")))
}
pub(super) async fn check(c: &mut PgConnection, lease: &Lease) -> Result<(), SearchError> {
    let (id, epoch, revision) = owner(c).await?;
    if id != lease.installation || epoch != lease.epoch || revision != lease.legacy_revision {
        return Err(SearchError::Stale);
    }
    let valid: Option<bool> = sqlx::query_scalar("SELECT generation=$2 AND worker_token=$3 AND step=$4 AND lease_until>clock_timestamp() FROM openmis_control.search_projection_state WHERE installation_id=$1 FOR UPDATE")
        .bind(&id).bind(&lease.generation).bind(&lease.token).bind(lease.step).fetch_optional(c).await?;
    if valid != Some(true) {
        return Err(SearchError::Stale);
    }
    Ok(())
}
impl ControlStore {
    /// Identity of the current derived generation, including an incomplete scan.
    /// An invalidated or legacy-owned generation is never treated as current.
    pub async fn search_generation(&self) -> Result<Option<String>, SearchError> {
        Ok(sqlx::query_scalar("SELECT s.generation FROM openmis_control.search_projection_state s JOIN openmis_control.installation i ON i.id=s.installation_id LEFT JOIN openmis_control.derived_search_generation g ON g.installation_id=i.id WHERE i.singleton AND i.active_family='openmis' AND s.epoch=i.epoch AND s.legacy_revision=coalesce(g.revision,0)")
            .fetch_optional(&self.pool).await?)
    }
    pub async fn search_readiness(&self) -> Result<Readiness, SearchError> {
        self.readiness_for(None).await
    }

    /// Check every property used in a typed query's predicates and ordering.
    /// All changes without an explicit single-property proof remain relevant.
    pub async fn search_readiness_for(&self, fields: &[String]) -> Result<Readiness, SearchError> {
        if fields.len() > 69
            || fields
                .iter()
                .any(|f| !f.starts_with("property:") || f.len() > 521)
        {
            return Err(SearchError::Invalid);
        }
        let mut keys = fields.to_vec();
        keys.push("*".into());
        self.readiness_for(Some(&keys)).await
    }

    async fn readiness_for(&self, fields: Option<&[String]>) -> Result<Readiness, SearchError> {
        // One MVCC snapshot. A completed publication atomically exchanges its
        // barrier for a pending event and advances the corresponding clock.
        let row = sqlx::query(
            "SELECT i.epoch,i.active_family,i.mode,coalesce(g.revision,0) AS legacy_revision,
                s.generation,s.step,s.epoch AS built_epoch,s.legacy_revision AS built_revision,
                s.scan_complete,coalesce(c.revision,0) AS publication_revision,
                (SELECT coalesce(sum(r.revision),0)::bigint FROM openmis_control.search_field_revision r
                 WHERE r.installation_id=i.id AND r.field=ANY($1::text[])) AS field_revision,
                EXISTS(SELECT 1 FROM openmis_control.search_pending p WHERE p.installation_id=i.id
                    AND ($1 IS NULL OR openmis_control.search_changed_field(p.scopes)=ANY($1))) AS pending,
                EXISTS(SELECT 1 FROM openmis_control.publication_barrier b
                    JOIN openmis_control.operation o ON o.id=b.operation_id
                    WHERE $1 IS NULL OR NOT (o.publication_scopes ? b.resource)
                       OR openmis_control.search_changed_field(o.publication_scopes)=ANY($1)) AS blocked
             FROM openmis_control.installation i
             LEFT JOIN openmis_control.derived_search_generation g ON g.installation_id=i.id
             LEFT JOIN openmis_control.search_projection_state s ON s.installation_id=i.id
             LEFT JOIN openmis_control.search_publication_clock c ON c.installation_id=i.id
             WHERE i.singleton",
        )
        .bind(fields)
        .fetch_optional(&self.pool).await?;
        let Some(row) = row else {
            return Ok(Readiness::Unavailable);
        };
        if row.get::<&str, _>("active_family") != "openmis"
            || !matches!(row.get::<&str, _>("mode"), "enabled" | "blocked")
            || row.get::<bool, _>("blocked")
        {
            return Ok(Readiness::Unavailable);
        }
        let epoch: i64 = row.get("epoch");
        let legacy_revision: i64 = row.get("legacy_revision");
        let generation: Option<String> = row.get("generation");
        if generation.is_none()
            || row.get::<Option<i64>, _>("built_epoch") != Some(epoch)
            || row.get::<Option<i64>, _>("built_revision") != Some(legacy_revision)
            || row.get::<Option<bool>, _>("scan_complete") != Some(true)
            || row.get::<bool, _>("pending")
        {
            return Ok(Readiness::Rebuilding);
        }
        Ok(Readiness::Ready(Stamp {
            generation: generation.ok_or(SearchError::Unavailable)?,
            epoch,
            legacy_revision,
            publication_revision: row.get("publication_revision"),
            projection_step: row.get("step"),
            fields: fields.map(<[String]>::to_vec),
            field_revision: row.get("field_revision"),
        }))
    }
    pub async fn search_recheck(&self, expected: &Stamp) -> Result<(), SearchError> {
        let Readiness::Ready(current) = self.readiness_for(expected.fields.as_deref()).await?
        else {
            return Err(SearchError::Stale);
        };
        let stable = match &expected.fields {
            None => &current == expected,
            Some(_) => {
                current.epoch == expected.epoch
                    && current.generation == expected.generation
                    && current.legacy_revision == expected.legacy_revision
                    && current.field_revision == expected.field_revision
            }
        };
        stable.then_some(()).ok_or(SearchError::Stale)
    }
    pub async fn search_claim(&self, seconds: u32) -> Result<Lease, SearchError> {
        if !(1..=300).contains(&seconds) {
            return Err(SearchError::Invalid);
        }
        let mut tx = self.pool.begin().await?;
        let (installation, epoch, legacy_revision) = owner(&mut tx).await?;
        // A transaction advisory lock serializes absent-row creation, too.
        sqlx::query("SELECT pg_advisory_xact_lock(2828,1)")
            .execute(&mut *tx)
            .await?;
        let row = sqlx::query("SELECT *,lease_until>clock_timestamp() AS held FROM openmis_control.search_projection_state WHERE installation_id=$1 FOR UPDATE")
            .bind(&installation).fetch_optional(&mut *tx).await?;
        let current = row.as_ref().is_some_and(|r| {
            r.get::<i64, _>("epoch") == epoch
                && r.get::<i64, _>("legacy_revision") == legacy_revision
        });
        if current && row.as_ref().is_some_and(|r| r.get::<bool, _>("held")) {
            return Err(SearchError::Busy);
        }
        let row = if current {
            sqlx::query("UPDATE openmis_control.search_projection_state SET worker_token=gen_random_uuid()::text,lease_until=clock_timestamp()+make_interval(secs=>$2) WHERE installation_id=$1 RETURNING *")
                .bind(&installation).bind(f64::from(seconds)).fetch_one(&mut *tx).await?
        } else {
            sqlx::query("INSERT INTO openmis_control.search_projection_state(installation_id,generation,epoch,legacy_revision,encoding,worker_token,lease_until) VALUES($1,gen_random_uuid()::text,$2,$3,1,gen_random_uuid()::text,clock_timestamp()+make_interval(secs=>$4)) ON CONFLICT(installation_id) DO UPDATE SET generation=EXCLUDED.generation,epoch=EXCLUDED.epoch,legacy_revision=EXCLUDED.legacy_revision,encoding=1,worker_token=EXCLUDED.worker_token,lease_until=EXCLUDED.lease_until,checkpoint=NULL,scan_complete=false,schema_document='{}',step=openmis_control.search_projection_state.step+1 RETURNING *")
                .bind(&installation).bind(epoch).bind(legacy_revision).bind(f64::from(seconds)).fetch_one(&mut *tx).await?
        };
        let lease = Lease {
            installation,
            epoch,
            legacy_revision,
            generation: row.get("generation"),
            token: row.get("worker_token"),
            step: row.get("step"),
            checkpoint: row.get("checkpoint"),
            scan_complete: row.get("scan_complete"),
        };
        tx.commit().await?;
        Ok(lease)
    }
    pub async fn search_pending(
        &self,
        lease: &Lease,
        limit: u16,
    ) -> Result<Vec<Pending>, SearchError> {
        if !(1..=256).contains(&limit) {
            return Err(SearchError::Invalid);
        }
        let mut tx = self.pool.begin().await?;
        check(&mut tx, lease).await?;
        let rows = sqlx::query("WITH batch AS (SELECT operation_id,scopes FROM openmis_control.search_pending WHERE installation_id=$1 ORDER BY operation_id LIMIT $2) SELECT operation_id,CASE WHEN sum(octet_length(scopes::text)) OVER()<=16777216 THEN scopes END AS scopes FROM batch ORDER BY operation_id")
            .bind(&lease.installation).bind(i64::from(limit)).fetch_all(&mut *tx).await?;
        let result = rows
            .into_iter()
            .map(|r| {
                Ok(Pending {
                    operation: r.get("operation_id"),
                    scopes: serde_json::from_value(
                        r.get::<Option<serde_json::Value>, _>("scopes")
                            .ok_or(SearchError::Capacity)?,
                    )
                    .map_err(|_| SearchError::Unavailable)?,
                })
            })
            .collect();
        tx.commit().await?;
        result
    }
    pub async fn search_release(&self, lease: Lease) -> Result<(), SearchError> {
        let rows = sqlx::query("UPDATE openmis_control.search_projection_state SET lease_until=clock_timestamp() WHERE installation_id=$1 AND generation=$2 AND worker_token=$3 AND step=$4")
            .bind(&lease.installation).bind(&lease.generation).bind(&lease.token).bind(lease.step).execute(&self.pool).await?.rows_affected();
        if rows != 1 {
            return Err(SearchError::Stale);
        }
        Ok(())
    }
}
