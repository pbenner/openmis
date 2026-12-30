use super::*;
use crate::openbis_7_0::{
    access::AccessDirectory,
    records::{ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadBarrier, RecordKind, query_resource},
};
use openmis_domain::authorization::instance_administrator;
use sqlx::PgPool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Global model impact reports contain cross-workspace counts. Only a current
/// instance administrator can inspect them, under all relevant read barriers.
pub struct ModelInspector<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    max_bytes: usize,
    deadline: Duration,
}
impl<B: ReadBarrier> ModelInspector<B> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        max_bytes: usize,
        deadline: Duration,
    ) -> Result<Self, ReadError> {
        if !(1024..=64 * 1024 * 1024).contains(&max_bytes)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            pool,
            access,
            barrier,
            max_bytes,
            deadline,
        })
    }
    pub async fn authorize(&self, actor: &str) -> Result<(), ReadError> {
        tokio::time::timeout(self.deadline, async {
            let permit = self.barrier.enter(vec![ACCESS_RESOURCE.into()]).await?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            sqlx::query("SET TRANSACTION READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            self.authorize_in(&mut tx, actor).await?;
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn authorize_in(
        &self,
        connection: &mut PgConnection,
        actor: &str,
    ) -> Result<(), ReadError> {
        if actor.is_empty() || actor.len() > 512 || actor.contains('\0') {
            return Err(ReadError::Invalid);
        }
        let context = self
            .access
            .current_in(connection, actor)
            .await
            .map_err(|_| ReadError::Unavailable)?
            .ok_or(ReadError::NotFound)?;
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| ReadError::Unavailable)?
                .as_secs(),
        )
        .map_err(|_| ReadError::Unavailable)?;
        if !instance_administrator(&context, now) {
            return Err(ReadError::NotFound);
        }
        Ok(())
    }
    pub async fn inspect(
        &self,
        actor: &str,
        desired: &[TargetDefinition],
        managed: &[DefinitionKey],
    ) -> Result<NativeState, ReadError> {
        tokio::time::timeout(self.deadline, async {
            let mut resources = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
            resources.extend(
                [
                    RecordKind::Objects,
                    RecordKind::Collections,
                    RecordKind::Datasets,
                ]
                .into_iter()
                .map(query_resource),
            );
            let permit = self.barrier.enter(resources).await?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            sqlx::query("SELECT set_config('statement_timeout',$1,true)")
                .bind(format!("{}ms", self.deadline.as_millis()))
                .execute(&mut *tx)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            self.authorize_in(&mut tx, actor).await?;
            let state = inspect_in(&mut tx, desired, managed, self.max_bytes).await?;
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;
            Ok(state)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
}
