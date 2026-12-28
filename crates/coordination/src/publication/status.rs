//! Status authorization is deliberately Boolean-only. A pending operation may
//! check its retained scope despite its own access barrier, but this path cannot
//! return unpublished entity data or forecast revisions for public reads.
use super::Publication;
use openmis_compatibility::openbis_7_0::records::{
    ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadError,
};
use sqlx::Row;
use std::future::Future;

impl Publication {
    pub async fn authorize_operation_status<F, Fut>(
        &self,
        id: &str,
        revision: i64,
        authorize: F,
    ) -> Result<bool, ReadError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<bool, ReadError>>,
    {
        if id.is_empty() || id.len() > 128 || revision < 0 {
            return Err(ReadError::Invalid);
        }
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| ReadError::Capacity)?;
        tokio::time::timeout(self.limits.deadline, async {
            let before = self.status_snapshot(id, revision).await?;
            let authorized = authorize().await?;
            if self.status_snapshot(id, revision).await? != before {
                return Err(ReadError::Unavailable);
            }
            Ok(authorized)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn status_snapshot(
        &self,
        id: &str,
        revision: i64,
    ) -> Result<(String, i64, String, i64, i64), ReadError> {
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let row=sqlx::query("SELECT i.id,i.epoch,o.state,coalesce((SELECT version FROM openmis_control.publication_version WHERE resource=$3),0) AS access_version,coalesce((SELECT version FROM openmis_control.publication_version WHERE resource=$4),0) AS definition_version FROM openmis_control.installation i JOIN openmis_control.operation o ON o.installation_id=i.id WHERE i.singleton AND o.id=$1 AND o.revision=$2 AND (o.state IN ('completed','failed','cancelled') OR (o.owner_epoch=i.epoch AND i.active_family='openmis')) AND NOT EXISTS(SELECT 1 FROM openmis_control.publication_barrier WHERE resource IN ($3,$4) AND operation_id<>$1) AND NOT EXISTS(SELECT 1 FROM openmis_control.writer_fence WHERE installation_id=i.id AND old_epoch=i.epoch AND verified_at IS NULL)")
            .bind(id).bind(revision).bind(ACCESS_RESOURCE).bind(DEFINITION_RESOURCE).fetch_optional(&mut *tx).await.map_err(|_|ReadError::Unavailable)?.ok_or(ReadError::Unavailable)?;
        let result = (
            row.get("id"),
            row.get("epoch"),
            row.get("state"),
            row.get("access_version"),
            row.get("definition_version"),
        );
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok(result)
    }
}
