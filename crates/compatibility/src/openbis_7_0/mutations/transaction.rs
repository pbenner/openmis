use super::{MutationError, database_error};
use crate::openbis_7_0::access::AccessDirectory;
use openmis_domain::authorization::AccessContext;
use sqlx::PgConnection;

/// Created last, after all validation locks. Rolling back to any earlier savepoint
/// releases this seal, even when the connection and top-level XID are unchanged.
pub(crate) struct TransactionSeal {
    identity: (i32, String),
    key: i64,
}
impl TransactionSeal {
    pub async fn capture(connection: &mut PgConnection) -> Result<Self, MutationError> {
        let identity = sqlx::query_as("SELECT pg_backend_pid(),pg_current_xact_id()::text")
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let key: i64 = sqlx::query_scalar("SELECT hashtextextended(gen_random_uuid()::text,0)")
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
            .bind(key)
            .fetch_one(connection)
            .await
            .map_err(database_error)?;
        if !acquired {
            return Err(MutationError::Busy);
        }
        Ok(Self { identity, key })
    }
    pub async fn check(&self, connection: &mut PgConnection) -> Result<(), MutationError> {
        let identity: (i32, String) =
            sqlx::query_as("SELECT pg_backend_pid(),pg_current_xact_id()::text")
                .fetch_one(&mut *connection)
                .await
                .map_err(database_error)?;
        let held: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND pid=pg_backend_pid() AND granted AND mode='ExclusiveLock' AND classid::bigint=(($1::bigint >> 32) & 4294967295) AND objid::bigint=($1::bigint & 4294967295) AND objsubid=1)")
            .bind(self.key).fetch_one(connection).await.map_err(database_error)?;
        if identity != self.identity || !held {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}

pub(crate) async fn lock_access(
    connection: &mut PgConnection,
    creates_grant: bool,
) -> Result<(), MutationError> {
    // Permission edits must acquire the exclusive mode first. SHARE allows
    // concurrent ordinary writes, while preventing grant/membership phantoms.
    let sql = if creates_grant {
        "LOCK TABLE persons,authorization_groups,authorization_group_persons,role_assignments IN SHARE ROW EXCLUSIVE MODE NOWAIT"
    } else {
        "LOCK TABLE persons,authorization_groups,authorization_group_persons,role_assignments IN SHARE MODE NOWAIT"
    };
    sqlx::query(sql)
        .execute(connection)
        .await
        .map_err(database_error)?;
    Ok(())
}
pub(crate) async fn context(
    connection: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
) -> Result<(AccessContext, i64), MutationError> {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
    let context = access
        .current_in(&mut *connection, actor)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .filter(|c| c.identity.valid_at(now))
        .ok_or(MutationError::Forbidden)?;
    crate::openbis_7_0::history::verify_native_history_rules_in(connection).await?;
    Ok((context, now))
}
