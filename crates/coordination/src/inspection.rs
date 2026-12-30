//! Principal-scoped, bounded receipt inspection. Native target authorization is
//! still required in the service before any receipt or cursor is exposed.
use crate::{
    control::ControlStore,
    operation::{self, OperationError, OperationRecord, OperationState},
};
mod public;
pub use public::{PublicOperation, PublicOperationQuery};
#[derive(Clone)]
pub struct OperationScope {
    pub principal: String,
    pub administrator: bool,
}
#[derive(Clone)]
pub struct OperationQuery {
    pub scope: OperationScope,
    pub state: Option<OperationState>,
    pub limit: u32,
}
impl OperationQuery {
    fn validate(&self) -> Result<(), OperationError> {
        if !(1..=200).contains(&self.limit)
            || self.scope.principal.is_empty()
            || self.scope.principal.len() > 512
        {
            Err(OperationError::Invalid)
        } else {
            Ok(())
        }
    }
}
impl ControlStore {
    /// Immutable dispatch identity, scoped before selecting a larger receipt budget.
    pub async fn public_operation_kind(
        &self,
        scope: &OperationScope,
        id: &str,
    ) -> Result<Option<String>, OperationError> {
        sqlx::query_scalar("SELECT operation_id FROM openmis_control.operation WHERE id=$1 AND (principal=$2 OR $3)").bind(id).bind(&scope.principal).bind(scope.administrator).fetch_optional(&self.pool).await.map_err(|_|OperationError::Unavailable)
    }

    pub async fn inspect_operation(
        &self,
        scope: &OperationScope,
        id: &str,
        max_bytes: u32,
    ) -> Result<Option<OperationRecord>, OperationError> {
        if !(1..=201_326_592).contains(&max_bytes) {
            return Err(OperationError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| OperationError::Unavailable)?;
        // Check the whole row before fetching payloads, in the same snapshot.
        // pg_column_size alone measures compressed TOAST storage, not allocations.
        let size:Option<i64>=sqlx::query_scalar("SELECT coalesce(octet_length(request_body),0)::bigint+coalesce(octet_length(result_body),0)+coalesce(octet_length(intended_result_body),0)+octet_length(targets::text)+octet_length(allocated_ids::text)+octet_length(publication_scopes::text)+coalesce(octet_length(result_identity::text),0)+coalesce(octet_length(receipt_authorization::text),0)+4096 FROM openmis_control.operation WHERE id=$1 AND (principal=$2 OR $3)").bind(id).bind(&scope.principal).bind(scope.administrator).fetch_optional(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        let Some(size) = size else {
            return Ok(None);
        };
        if size > i64::from(max_bytes) {
            return Err(OperationError::Capacity);
        }
        let result = operation::load(&mut tx, id).await?;
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(result)
    }
    /// Ordered by immutable acceptance timestamp and ID. This is a candidate
    /// scan, never a public page: the caller must filter current target visibility.
    pub async fn operation_candidates(
        &self,
        query: &OperationQuery,
        after: Option<&str>,
        batch: u32,
    ) -> Result<Vec<String>, OperationError> {
        query.validate()?;
        if !(1..=200).contains(&batch) {
            return Err(OperationError::Invalid);
        }
        sqlx::query_scalar("SELECT o.id FROM openmis_control.operation o WHERE (o.principal=$1 OR $2) AND ($3::text IS NULL OR o.state=$3) AND ($4::text IS NULL OR (o.accepted_at,o.id)>(SELECT accepted_at,id FROM openmis_control.operation WHERE id=$4)) ORDER BY o.accepted_at,o.id LIMIT $5")
            .bind(&query.scope.principal).bind(query.scope.administrator).bind(query.state.map(OperationState::as_str)).bind(after).bind(i64::from(batch)).fetch_all(&self.pool).await.map_err(|_|OperationError::Unavailable)
    }
    pub async fn operation_cursor(
        &self,
        query: &OperationQuery,
        after: &str,
    ) -> Result<String, OperationError> {
        query.validate()?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended('openmis-operation-cursors',0))",
        )
        .execute(&mut *tx)
        .await
        .map_err(|_| OperationError::Unavailable)?;
        sqlx::query("DELETE FROM openmis_control.operation_cursor WHERE token IN (SELECT token FROM openmis_control.operation_cursor WHERE expires_at<=clock_timestamp() ORDER BY expires_at LIMIT 1024)").execute(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        let existing:Option<String>=sqlx::query_scalar("SELECT token::text FROM openmis_control.operation_cursor WHERE principal=$1 AND administrator=$2 AND state IS NOT DISTINCT FROM $3 AND page_limit=$4 AND after_id=$5 AND expires_at>clock_timestamp() LIMIT 1").bind(&query.scope.principal).bind(query.scope.administrator).bind(query.state.map(OperationState::as_str)).bind(i64::from(query.limit)).bind(after).fetch_optional(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if let Some(token) = existing {
            tx.commit().await.map_err(|_| OperationError::Unavailable)?;
            return Ok(token);
        }
        let full:bool=sqlx::query_scalar("SELECT count(*)>=20000 OR count(*) FILTER(WHERE principal=$1)>=256 FROM openmis_control.operation_cursor").bind(&query.scope.principal).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if full {
            return Err(OperationError::Capacity);
        }
        let token=sqlx::query_scalar("INSERT INTO openmis_control.operation_cursor(principal,administrator,state,page_limit,after_id) VALUES($1,$2,$3,$4,$5) RETURNING token::text").bind(&query.scope.principal).bind(query.scope.administrator).bind(query.state.map(OperationState::as_str)).bind(i64::from(query.limit)).bind(after).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(token)
    }
    pub async fn resolve_operation_cursor(
        &self,
        query: &OperationQuery,
        token: &str,
    ) -> Result<String, OperationError> {
        query.validate()?;
        if token.len() != 36
            || token.bytes().enumerate().any(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b != b'-'
                } else {
                    !b.is_ascii_hexdigit()
                }
            })
        {
            return Err(OperationError::Invalid);
        }
        sqlx::query_scalar("SELECT after_id FROM openmis_control.operation_cursor WHERE token::text=$1 AND principal=$2 AND administrator=$3 AND state IS NOT DISTINCT FROM $4 AND page_limit=$5 AND expires_at>clock_timestamp()")
            .bind(token).bind(&query.scope.principal).bind(query.scope.administrator).bind(query.state.map(OperationState::as_str)).bind(i64::from(query.limit)).fetch_optional(&self.pool).await.map_err(|_|OperationError::Unavailable)?.ok_or(OperationError::Invalid)
    }
}
