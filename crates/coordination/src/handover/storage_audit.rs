//! Completed journal receipts and before-images are retained evidence, not
//! pending work. Unknown files, unresolved decisions and unbound stages block.
mod staging;
use super::{Blocker, HandoverError, unavailable};
use crate::{
    control::ControlStore,
    fencing::FenceInventory,
    storage_participant::{
        filesystem::Directory,
        manifest::{Change, Kind, Manifest},
    },
};
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};
use std::collections::{BTreeMap, BTreeSet};

fn names(root: &Directory) -> Result<Vec<String>, HandoverError> {
    let entries = rustix::fs::Dir::read_from(&*root.fd).map_err(|_| HandoverError::Unavailable)?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_| HandoverError::Unavailable)?;
        let name = entry
            .file_name()
            .to_str()
            .map_err(|_| HandoverError::WrongIdentity)?;
        if matches!(name, "." | "..") {
            continue;
        }
        if names.len() >= 100_000 {
            return Err(HandoverError::Incomplete);
        }
        names.push(name.to_owned());
    }
    names.sort();
    Ok(names)
}
fn locked_empty(root: &Directory, name: &str) -> Result<(), HandoverError> {
    let version = root
        .version(name, false, 0)
        .map_err(|_| HandoverError::Incomplete)?
        .ok_or(HandoverError::Incomplete)?;
    if version.kind != Kind::File || version.size != 0 {
        return Err(HandoverError::Incomplete);
    }
    let file = root
        .file(name, OFlags::RDONLY, Mode::empty())
        .map_err(|_| HandoverError::Incomplete)?;
    rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
        .map_err(|_| HandoverError::Incomplete)
}
struct Receipt {
    operation: String,
    transaction: String,
    generation: i64,
    outcome: String,
    intent: Value,
}
fn journals(
    state: &Directory,
    staging: &Directory,
    receipts: &[Receipt],
    chunks: &BTreeMap<String, staging::Chunk>,
) -> Result<(), HandoverError> {
    let mut expected = BTreeMap::new();
    let mut backups = BTreeMap::new();
    for receipt in receipts {
        let manifest: Manifest = serde_json::from_value(receipt.intent.clone())
            .map_err(|_| HandoverError::Incomplete)?;
        if !manifest.valid_format() {
            return Err(HandoverError::Incomplete);
        }
        let dir = state
            .read_directory(&receipt.transaction)
            .map_err(|_| HandoverError::Incomplete)?;
        if dir.mount != state.mount {
            return Err(HandoverError::WrongIdentity);
        }
        let envelope = json!({"format":"openmis.storage-journal/1","operation":receipt.operation,"transaction":receipt.transaction,"generation_epoch":receipt.generation,"intent":receipt.intent});
        let decision = json!({"operation":receipt.operation,"outcome":receipt.outcome});
        for (file, value) in [
            ("manifest.json", &envelope),
            ("decision.json", &decision),
            ("resolved.json", &decision),
        ] {
            if dir
                .read_json(file)
                .map_err(|_| HandoverError::Incomplete)?
                .as_ref()
                != Some(value)
            {
                return Err(HandoverError::Incomplete);
            }
        }
        let prepared = dir
            .read_json("prepared.json")
            .map_err(|_| HandoverError::Incomplete)?;
        if (receipt.outcome == "commit" && prepared.is_none())
            || prepared.is_some_and(|v| v != json!({"operation":receipt.operation}))
        {
            return Err(HandoverError::Incomplete);
        }
        let mut allowed: BTreeSet<String> = [
            "lock",
            "manifest.json",
            "decision.json",
            "resolved.json",
            "prepared.json",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        if manifest.ordered.is_some() && receipt.outcome == "commit" {
            for index in 0..manifest.changes.len() {
                let name = format!("step-{index}.json");
                if dir
                    .read_json(&name)
                    .map_err(|_| HandoverError::Incomplete)?
                    != Some(json!({"operation":receipt.operation,"step":index}))
                {
                    return Err(HandoverError::Incomplete);
                }
                allowed.insert(name);
            }
        }
        if names(&dir)?
            .iter()
            .any(|name| !allowed.contains(name.as_str()))
        {
            return Err(HandoverError::Incomplete);
        }
        locked_empty(&dir, "lock")?;
        expected.insert(receipt.transaction.clone(), ());
        if receipt.outcome == "commit" {
            let backup = staging
                .read_directory(&receipt.transaction)
                .map_err(|_| HandoverError::Incomplete)?;
            if backup.mount != staging.mount {
                return Err(HandoverError::WrongIdentity);
            }
            let mut retained = BTreeSet::new();
            for (index, change) in manifest.changes.iter().enumerate() {
                let before = match change {
                    Change::Put { before, .. } => before.as_ref(),
                    Change::Remove { before, .. } => Some(before),
                    Change::Move { .. } => None,
                };
                if let Some(before) = before {
                    let name = format!("before-{index}");
                    backup
                        .require(&name, before, false, u64::MAX)
                        .map_err(|_| HandoverError::Incomplete)?;
                    retained.insert(name);
                }
            }
            if names(&backup)?.into_iter().collect::<BTreeSet<_>>() != retained {
                return Err(HandoverError::Incomplete);
            }
            backups.insert(receipt.transaction.clone(), ());
        }
    }
    for name in names(state)? {
        if name == "leases" {
            let leases = state
                .read_directory(&name)
                .map_err(|_| HandoverError::Incomplete)?;
            if leases.mount != state.mount {
                return Err(HandoverError::WrongIdentity);
            }
            for key in names(&leases)? {
                if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err(HandoverError::Incomplete);
                }
                locked_empty(&leases, &key)?;
            }
        } else if name == "staging-cleanup" {
            let cleanup = state
                .read_directory(&name)
                .map_err(|_| HandoverError::Incomplete)?;
            if cleanup.mount != state.mount || names(&cleanup)? != ["lock"] {
                return Err(HandoverError::Incomplete);
            }
            locked_empty(&cleanup, "lock")?;
        } else if !expected.contains_key(&name) {
            return Err(HandoverError::Incomplete);
        }
        let stat = rustix::fs::statat(&*state.fd, &name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| HandoverError::Incomplete)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Err(HandoverError::Incomplete);
        }
    }
    staging::inspect(staging, &backups, chunks)?;
    Ok(())
}
pub(super) async fn inspect(
    connection: &mut PgConnection,
    inventory: &FenceInventory,
) -> Result<Vec<Blocker>, HandoverError> {
    let resources: Vec<String> = sqlx::query_scalar(
        "SELECT resource FROM openmis_control.storage_binding ORDER BY resource",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(unavailable)?;
    let mut blockers = Vec::new();
    for resource in resources {
        let roots = inventory
            .workers
            .iter()
            .find(|w| w.resource == resource)
            .and_then(|w| w.storage.as_ref())
            .ok_or(HandoverError::WrongIdentity)?;
        let (count,bytes):(i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(octet_length(manifest::text)),0)::bigint FROM openmis_control.storage_intent WHERE resource=$1").bind(&resource).fetch_one(&mut *connection).await.map_err(unavailable)?;
        if count > 100_000 || bytes > 67_108_864 {
            return Err(HandoverError::Incomplete);
        }
        let rows=sqlx::query("SELECT p.transaction_id,p.generation_epoch,p.state,o.id,o.state AS operation_state,d.outcome,s.manifest FROM openmis_control.storage_intent s JOIN openmis_control.participant p ON p.operation_id=s.operation_id AND p.resource=s.resource JOIN openmis_control.operation o ON o.id=s.operation_id LEFT JOIN openmis_control.decision d ON d.operation_id=o.id WHERE s.resource=$1 ORDER BY p.transaction_id").bind(&resource).fetch_all(&mut *connection).await.map_err(unavailable)?;
        let mut receipts = Vec::new();
        let mut unresolved = false;
        for row in rows {
            let outcome: Option<String> = row.get("outcome");
            if !matches!(
                row.get::<&str, _>("operation_state"),
                "completed" | "failed" | "cancelled"
            ) || !matches!(
                (row.get::<&str, _>("state"), outcome.as_deref()),
                ("committed", Some("commit")) | ("aborted", Some("abort"))
            ) {
                unresolved = true;
                break;
            }
            receipts.push(Receipt {
                operation: row.get("id"),
                transaction: row.get("transaction_id"),
                generation: row.get("generation_epoch"),
                outcome: outcome.ok_or(HandoverError::Incomplete)?,
                intent: row.get("manifest"),
            });
        }
        if unresolved {
            blockers.push(Blocker {
                check: format!("storage-journal:{resource}"),
                count: 1,
            });
            continue;
        }
        let state =
            Directory::open_read_root(&roots.state).map_err(|_| HandoverError::Unavailable)?;
        let staging =
            Directory::open_read_root(&roots.staging).map_err(|_| HandoverError::Unavailable)?;
        let chunks = staging::accepted(connection, &resource).await?;
        match journals(&state, &staging, &receipts, &chunks) {
            Ok(()) => (),
            Err(HandoverError::Incomplete) => blockers.push(Blocker {
                check: format!("storage-journal:{resource}"),
                count: 1,
            }),
            Err(error) => return Err(error),
        }
    }
    Ok(blockers)
}
impl ControlStore {
    /// Advisory local-operator inspection. This read-only audit grants no physical
    /// fencing proof or ownership, and accepts only explicitly bound root paths.
    pub async fn inspect_storage_settlement(
        &self,
        inventory: &FenceInventory,
    ) -> Result<Vec<Blocker>, HandoverError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        crate::fencing::controller::verify_storage_roots(&mut connection, inventory)
            .await
            .map_err(|_| HandoverError::WrongIdentity)?;
        inspect(&mut connection, inventory).await
    }
}
