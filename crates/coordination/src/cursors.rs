//! Bounded, expiring cursors shared across replicas. No native keys, permissions
//! or checkpoint bodies are disclosed in the public token.
use crate::{control::ControlStore, operation::OperationError};
use serde_json::Value;
fn validate(principal: &str, query: &Value) -> Result<(), OperationError> {
    if principal.is_empty()
        || principal.len() > 512
        || principal.contains('\0')
        || !query.is_object()
        || query.to_string().len() > 8192
    {
        Err(OperationError::Invalid)
    } else {
        Ok(())
    }
}
impl ControlStore {
    pub async fn save_read_cursor(
        &self,
        principal: &str,
        query: &Value,
        checkpoint: &Value,
    ) -> Result<String, OperationError> {
        validate(principal, query)?;
        if !(checkpoint.is_object() || checkpoint.is_array())
            || checkpoint.to_string().len() > 16384
        {
            return Err(OperationError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        let fits: bool = sqlx::query_scalar(
            "SELECT octet_length($1::jsonb::text)<=8192 AND octet_length($2::jsonb::text)<=16384",
        )
        .bind(query)
        .bind(checkpoint)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| OperationError::Unavailable)?;
        if !fits {
            return Err(OperationError::Invalid);
        }
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('openmis-read-cursors',0))")
            .execute(&mut *tx)
            .await
            .map_err(|_| OperationError::Unavailable)?;
        sqlx::query("DELETE FROM openmis_control.read_cursor WHERE token IN (SELECT token FROM openmis_control.read_cursor WHERE expires_at<=clock_timestamp() ORDER BY expires_at LIMIT 1024)").execute(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        let existing:Option<String>=sqlx::query_scalar("SELECT token::text FROM openmis_control.read_cursor WHERE principal=$1 AND query=$2 AND checkpoint=$3 AND expires_at>clock_timestamp() LIMIT 1").bind(principal).bind(query).bind(checkpoint).fetch_optional(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if let Some(token) = existing {
            tx.commit().await.map_err(|_| OperationError::Unavailable)?;
            return Ok(token);
        }
        let full:bool=sqlx::query_scalar("SELECT count(*)>=20000 OR count(*) FILTER(WHERE principal=$1)>=256 FROM openmis_control.read_cursor").bind(principal).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if full {
            return Err(OperationError::Capacity);
        }
        let token=sqlx::query_scalar("INSERT INTO openmis_control.read_cursor(principal,query,checkpoint) VALUES($1,$2,$3) RETURNING token::text").bind(principal).bind(query).bind(checkpoint).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(token)
    }
    pub async fn resolve_read_cursor(
        &self,
        principal: &str,
        query: &Value,
        token: &str,
    ) -> Result<Value, OperationError> {
        validate(principal, query)?;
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
        sqlx::query_scalar("SELECT checkpoint FROM openmis_control.read_cursor WHERE token::text=$1 AND principal=$2 AND query=$3 AND expires_at>clock_timestamp()").bind(token).bind(principal).bind(query).fetch_optional(&self.pool).await.map_err(|_|OperationError::Unavailable)?.ok_or(OperationError::Invalid)
    }
}
