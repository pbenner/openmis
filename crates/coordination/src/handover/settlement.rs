//! Read actual pending work after physical retirement. Retained notifications
//! without a consumer are not pending jobs; unseen messages for a consumer are.
use super::{Blocker, HandoverError};
use crate::fencing::DatabaseFenceSettings;
use serde::{Deserialize, Serialize};
use sqlx::{ConnectOptions, Connection, PgConnection, Row, postgres::PgConnectOptions};
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrainKind {
    Journal,
    Queue,
    Transfer,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrainPath {
    pub resource: String,
    pub kind: DrainKind,
    pub path: PathBuf,
    /// Inspect the pinned 7.0.0 DSS queue header without deserializing commands.
    pub native_command_queue: bool,
}
pub(super) fn path_identity(path: &DrainPath) -> Result<serde_json::Value, HandoverError> {
    if !path.path.is_absolute()
        || path
            .path
            .canonicalize()
            .map_err(|_| HandoverError::Unavailable)?
            != path.path
    {
        return Err(HandoverError::WrongIdentity);
    }
    let m = fs::symlink_metadata(&path.path).map_err(|_| HandoverError::Unavailable)?;
    if m.file_type().is_symlink()
        || (path.native_command_queue
            && (!m.is_file() || m.nlink() != 1 || path.kind != DrainKind::Queue))
        || (!path.native_command_queue && !m.is_dir())
    {
        return Err(HandoverError::WrongIdentity);
    }
    let m = if path.native_command_queue {
        fs::symlink_metadata(path.path.parent().ok_or(HandoverError::Invalid)?)
            .map_err(|_| HandoverError::Unavailable)?
    } else {
        m
    };
    Ok(serde_json::json!({"device":m.dev(),"inode":m.ino()}))
}
pub(super) fn paths(
    paths: &[DrainPath],
    identities: &serde_json::Value,
) -> Result<Vec<Blocker>, HandoverError> {
    let mut blockers = Vec::new();
    for path in paths {
        if identities.get(&path.resource) != Some(&path_identity(path)?) {
            return Err(HandoverError::WrongIdentity);
        }
        let count = if path.native_command_queue {
            match super::native_queue::inspect(&path.path) {
                Ok(pending) => i64::from(pending),
                Err(HandoverError::Incomplete) => 1,
                Err(error) => return Err(error),
            }
        } else {
            use crate::storage_participant::filesystem::Directory;
            let root =
                Directory::open_read_root(&path.path).map_err(|_| HandoverError::Unavailable)?;
            let initial = rustix::fs::fstat(&*root.fd).map_err(|_| HandoverError::Unavailable)?;
            if initial.st_dev
                != identities[&path.resource]["device"]
                    .as_u64()
                    .ok_or(HandoverError::WrongIdentity)?
                || initial.st_ino
                    != identities[&path.resource]["inode"]
                        .as_u64()
                        .ok_or(HandoverError::WrongIdentity)?
            {
                return Err(HandoverError::WrongIdentity);
            }
            let mut queue = vec![(root.clone(), 0)];
            let mut visited = 0;
            let mut files = 0;
            while let Some((directory, depth)) = queue.pop() {
                if depth > 64 {
                    return Err(HandoverError::Incomplete);
                }
                let entries = rustix::fs::Dir::read_from(&*directory.fd)
                    .map_err(|_| HandoverError::Unavailable)?;
                for entry in entries {
                    let entry = entry.map_err(|_| HandoverError::Unavailable)?;
                    let name = entry
                        .file_name()
                        .to_str()
                        .map_err(|_| HandoverError::WrongIdentity)?;
                    if matches!(name, "." | "..") {
                        continue;
                    }
                    visited += 1;
                    if visited > 100_000 {
                        return Err(HandoverError::Incomplete);
                    }
                    let stat = rustix::fs::statat(
                        &*directory.fd,
                        name,
                        rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
                    )
                    .map_err(|_| HandoverError::Unavailable)?;
                    if rustix::fs::FileType::from_raw_mode(stat.st_mode)
                        == rustix::fs::FileType::Directory
                    {
                        let child = directory
                            .read_directory(name)
                            .map_err(|_| HandoverError::WrongIdentity)?;
                        if child.mount != root.mount {
                            return Err(HandoverError::WrongIdentity);
                        }
                        queue.push((child, depth + 1));
                    } else {
                        files += 1;
                    }
                }
            }
            if path_identity(path)? != identities[&path.resource] {
                return Err(HandoverError::WrongIdentity);
            }
            files
        };
        if count > 0 {
            blockers.push(Blocker {
                check: format!("{:?}:{}", path.kind, path.resource).to_lowercase(),
                count,
            });
        }
    }
    Ok(blockers)
}
pub(super) async fn database(
    settings: &DatabaseFenceSettings,
    messages: bool,
) -> Result<Vec<Blocker>, HandoverError> {
    let options: PgConnectOptions = settings
        .database_url
        .parse()
        .map_err(|_| HandoverError::Invalid)?;
    let mut connection = PgConnection::connect_with(&options.disable_statement_logging())
        .await
        .map_err(super::unavailable)?;
    sqlx::query("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut connection)
        .await
        .map_err(super::unavailable)?;
    sqlx::query("SET LOCAL statement_timeout='10s'")
        .execute(&mut connection)
        .await
        .map_err(super::unavailable)?;
    let identity=sqlx::query("SELECT current_database() AS database,session_user::text AS role,system_identifier::text AS cluster FROM pg_control_system()").fetch_one(&mut connection).await.map_err(super::unavailable)?;
    if identity.get::<String, _>("database") != settings.database
        || identity.get::<String, _>("cluster") != settings.system_identifier
        || identity.get::<String, _>("role") != settings.operator_role
    {
        return Err(HandoverError::WrongIdentity);
    }
    let prepared: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_prepared_xacts WHERE database=current_database()",
    )
    .fetch_one(&mut connection)
    .await
    .map_err(super::unavailable)?;
    let sessions:i64=sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND backend_type='client backend' AND pid<>pg_backend_pid() AND xact_start IS NOT NULL").fetch_one(&mut connection).await.map_err(super::unavailable)?;
    // Every remaining login that can mutate this database must be accounted
    // for. CONNECT on PUBLIC is therefore unsuitable for a fenced installation.
    let unknown: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_roles r WHERE r.rolcanlogin AND r.rolname<>$1 AND r.rolname<>$2 AND (r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls OR (has_database_privilege(r.oid,current_database(),'CONNECT') AND (EXISTS(SELECT 1 FROM pg_namespace n WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema' AND has_schema_privilege(r.oid,n.oid,'CREATE')) OR EXISTS(SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema' AND c.relkind IN ('r','p','v','m','f') AND (has_table_privilege(r.oid,c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER') OR has_any_column_privilege(r.oid,c.oid,'INSERT,UPDATE'))) OR EXISTS(SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema' AND CASE WHEN c.relkind='S' THEN has_sequence_privilege(r.oid,c.oid,'USAGE,UPDATE') ELSE false END) OR EXISTS(SELECT 1 FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema' AND (p.provolatile='v' OR p.prosecdef) AND has_function_privilege(r.oid,p.oid,'EXECUTE')))))")
        .bind(&settings.operator_role).bind(&settings.recovery_role).fetch_one(&mut connection).await.map_err(super::unavailable)?;
    let mut result = Vec::new();
    for (check, count) in [
        ("unknown-mutators", unknown),
        ("prepared-transactions", prepared),
        ("live-transactions", sessions),
    ] {
        if count > 0 {
            result.push(Blocker {
                check: format!("{check}:{}", settings.resource),
                count,
            });
        }
    }
    if messages {
        let count:i64=sqlx::query_scalar("SELECT count(*) FROM public.last_seen_messages c WHERE c.last_seen_message_id IS NULL OR EXISTS(SELECT 1 FROM public.messages m WHERE m.id>c.last_seen_message_id)").fetch_one(&mut connection).await.map_err(super::unavailable)?;
        if count > 0 {
            result.push(Blocker {
                check: "message-consumers".into(),
                count,
            });
        }
    }
    sqlx::query("ROLLBACK")
        .execute(&mut connection)
        .await
        .map_err(super::unavailable)?;
    connection.close().await.map_err(super::unavailable)?;
    Ok(result)
}
