//! Prospective result revisions for trusted mutation workers. This does not
//! publish data: it forecasts this operation's one version increment, rejects
//! every foreign barrier, and is never installed in a public read service.
use super::{Publication, ReadVersion, records::revision};
use crate::{coordinator::Verification, operation};
use openmis_compatibility::openbis_7_0::records::{ReadBarrier, ReadError};
use sqlx::Row;
use std::sync::Arc;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

#[derive(Clone)]
pub struct ReceiptPublication {
    publication: Publication,
    operation: String,
    epoch: i64,
}
pub struct ReceiptPermit {
    owner: Arc<Semaphore>,
    _budget: OwnedSemaphorePermit,
    operation: String,
    resources: Vec<String>,
    before: ReadVersion,
    projected: ReadVersion,
    revision: String,
    cursor_revision: String,
    deadline: Instant,
}
impl Publication {
    /// Verification only receives coordinator-loaded operation records; public
    /// endpoints use the normal Publication barrier, never this receipt forecast.
    pub fn verification_barrier(&self, verification: &Verification<'_>) -> ReceiptPublication {
        ReceiptPublication::new(
            self.clone(),
            verification.operation.id.clone(),
            verification.operation.owner_epoch,
        )
    }
}
impl ReceiptPublication {
    pub(crate) fn new(publication: Publication, operation: String, epoch: i64) -> Self {
        Self {
            publication,
            operation,
            epoch,
        }
    }
    async fn snapshot(
        &self,
        resources: &[String],
    ) -> Result<(ReadVersion, ReadVersion), ReadError> {
        let mut tx = self
            .publication
            .store
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        operation::resolution_owner(&mut tx, self.epoch, false)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        crate::jobs::control::guard_operation(&mut tx, &self.operation, self.epoch)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let installation:Option<String>=sqlx::query_scalar("SELECT installation_id FROM openmis_control.operation WHERE id=$1 AND owner_epoch=$2 AND coordinated AND state NOT IN ('completed','failed','cancelled')").bind(&self.operation).bind(self.epoch).fetch_optional(&mut *tx).await.map_err(|_|ReadError::Unavailable)?;
        let installation = installation.ok_or(ReadError::Unavailable)?;
        let foreign:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.publication_barrier WHERE resource=ANY($1) AND operation_id<>$2)").bind(resources).bind(&self.operation).fetch_one(&mut *tx).await.map_err(|_|ReadError::Unavailable)?;
        if foreign {
            return Err(ReadError::Unavailable);
        }
        let rows=sqlx::query("SELECT coalesce(v.version,0) AS version,EXISTS(SELECT 1 FROM openmis_control.publication_barrier b WHERE b.resource=q.resource AND b.operation_id=$2) AS owned FROM unnest($1::text[]) WITH ORDINALITY AS q(resource,ordinal) LEFT JOIN openmis_control.publication_version v ON v.resource=q.resource ORDER BY q.ordinal").bind(resources).bind(&self.operation).fetch_all(&mut *tx).await.map_err(|_|ReadError::Unavailable)?;
        if rows.len() != resources.len() || !rows.iter().any(|r| r.get::<bool, _>("owned")) {
            return Err(ReadError::Invalid);
        }
        let mut current = Vec::with_capacity(rows.len());
        let mut projected = Vec::with_capacity(rows.len());
        for row in rows {
            let version: i64 = row.get("version");
            let owned: bool = row.get("owned");
            current.push(version);
            projected.push(
                version
                    .checked_add(i64::from(owned))
                    .ok_or(ReadError::Unavailable)?,
            );
        }
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok((
            ReadVersion {
                installation: installation.clone(),
                epoch: self.epoch,
                versions: current,
            },
            ReadVersion {
                installation,
                epoch: self.epoch,
                versions: projected,
            },
        ))
    }
}
impl ReadBarrier for ReceiptPublication {
    type Permit = ReceiptPermit;
    async fn enter(&self, resources: Vec<String>) -> Result<Self::Permit, ReadError> {
        let resources = self
            .publication
            .resources(resources)
            .map_err(|_| ReadError::Invalid)?;
        let budget = self
            .publication
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| ReadError::Capacity)?;
        let deadline = Instant::now() + self.publication.limits.deadline;
        let (before, projected) = tokio::time::timeout_at(deadline, self.snapshot(&resources))
            .await
            .map_err(|_| ReadError::Unavailable)??;
        Ok(ReceiptPermit {
            owner: self.publication.budget.clone(),
            _budget: budget,
            operation: self.operation.clone(),
            revision: revision(&resources, &projected, false),
            cursor_revision: revision(&resources, &projected, true),
            resources,
            before,
            projected,
            deadline,
        })
    }
    fn revision<'a>(&self, permit: &'a Self::Permit) -> &'a str {
        &permit.revision
    }
    fn cursor_revision<'a>(&self, permit: &'a Self::Permit) -> &'a str {
        &permit.cursor_revision
    }
    fn record_revision(
        &self,
        permit: &Self::Permit,
        resources: &[String],
    ) -> Result<String, ReadError> {
        if !Arc::ptr_eq(&self.publication.budget, &permit.owner)
            || self.operation != permit.operation
            || Instant::now() >= permit.deadline
            || resources.is_empty()
            || resources.windows(2).any(|p| p[0] >= p[1])
        {
            return Err(ReadError::Unavailable);
        }
        let versions = resources
            .iter()
            .map(|resource| {
                permit
                    .resources
                    .binary_search(resource)
                    .map(|i| permit.projected.versions[i])
                    .map_err(|_| ReadError::Unavailable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(revision(
            resources,
            &ReadVersion {
                installation: permit.projected.installation.clone(),
                epoch: permit.projected.epoch,
                versions,
            },
            false,
        ))
    }
    async fn finish(&self, permit: Self::Permit) -> Result<(), ReadError> {
        if !Arc::ptr_eq(&self.publication.budget, &permit.owner)
            || self.operation != permit.operation
            || Instant::now() >= permit.deadline
        {
            return Err(ReadError::Unavailable);
        }
        let (before, projected) =
            tokio::time::timeout_at(permit.deadline, self.snapshot(&permit.resources))
                .await
                .map_err(|_| ReadError::Unavailable)??;
        if before != permit.before || projected != permit.projected {
            return Err(ReadError::Unavailable);
        }
        Ok(())
    }
}
