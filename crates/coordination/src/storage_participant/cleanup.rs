//! Maintenance only: physical fencing, blocked admission, anchored descriptors,
//! and a retained installation lock are required throughout every bounded page.
use super::*;
use crate::fencing::WorkerKind;
use manifest::Kind;
use rustix::fs::Dir;
use sqlx::PgConnection;

/// Internal iterator capability. It cannot be constructed from an API token or
/// retargeted to a different root/generation. Restart a sweep after a process exit.
pub struct CleanupCursor {
    binding: Binding,
    epoch: i64,
    directory: Dir,
}
pub struct CleanupPage {
    pub examined: usize,
    pub removed: usize,
    pub retained: usize,
    pub next: Option<CleanupCursor>,
}
fn token(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == b'-'
            } else {
                c.is_ascii_digit() || (b'a'..=b'f').contains(&c)
            }
        })
}
async fn guard(c: &mut PgConnection, inner: &Inner) -> Result<(), StorageError> {
    sqlx::query("SET LOCAL lock_timeout='5s'")
        .execute(&mut *c)
        .await
        .map_err(|_| StorageError::Unavailable)?;
    // Admission, generation changes and recovery activation require UPDATE on
    // this row. The blocking task owns this transaction even if its caller exits.
    sqlx::query("SELECT singleton FROM openmis_control.installation WHERE singleton FOR SHARE")
        .fetch_one(&mut *c)
        .await
        .map_err(|_| StorageError::Unavailable)?;
    let ownership = ControlStore::recovery_ownership_in(c, inner.settings.epoch)
        .await
        .map_err(|_| StorageError::StaleOwner)?;
    if ownership.installation() != inner.settings.installation
        || !ownership.inventory().workers.iter().any(|w| {
            w.resource == inner.settings.resource
                && w.kind == WorkerKind::Storage
                && w.storage.is_some()
        })
    {
        return Err(StorageError::IntegrityIncident);
    }
    let binding: Option<serde_json::Value> = sqlx::query_scalar("SELECT identity FROM openmis_control.storage_binding WHERE resource=$1 AND installation_id=$2")
        .bind(&inner.settings.resource).bind(&inner.settings.installation).fetch_optional(c).await.map_err(|_| StorageError::Unavailable)?;
    if binding != Some(serde_json::to_value(&inner.binding).map_err(|_| StorageError::Invalid)?) {
        return Err(StorageError::IntegrityIncident);
    }
    Ok(())
}
async fn protected(
    c: &mut PgConnection,
    resource: &str,
    token: &str,
) -> Result<bool, StorageError> {
    // Stage claims are immutable, including after publication: retain every
    // claimed artifact as recovery evidence. Keep nonterminal accepted chunks
    // so resumable transfers survive the fenced restart as well.
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.storage_stage_claim WHERE resource=$1 AND artifact=$2) OR EXISTS(SELECT 1 FROM openmis_control.transfer_chunk c JOIN openmis_control.transfer t ON t.id=c.transfer_id WHERE t.resource=$1 AND c.staging_token=$2 AND t.state IN ('created','uploading','staged','publishing'))")
        .bind(resource).bind(token).fetch_one(c).await.map_err(|_| StorageError::Unavailable)
}
impl StorageParticipant {
    /// Delete only unclaimed private staging objects after verified retirement of
    /// all old writers. Never runs in an enabled generation. No native/state root
    /// is traversed, and no age-based inference grants permission to delete.
    /// `limit` bounds root entries; `max_tree_entries` bounds each abandoned tree.
    pub async fn cleanup_staging(
        &self,
        cursor: Option<CleanupCursor>,
        limit: usize,
        max_tree_entries: usize,
    ) -> Result<CleanupPage, StorageError> {
        if !(1..=256).contains(&limit) || !(1..=16_384).contains(&max_tree_entries) {
            return Err(StorageError::Invalid);
        }
        if cursor
            .as_ref()
            .is_some_and(|c| c.binding != self.inner.binding || c.epoch != self.epoch())
        {
            return Err(StorageError::StaleOwner);
        }
        let runtime = tokio::runtime::Handle::current();
        self.blocking(move |inner| {
            let mut tx = runtime
                .block_on(inner.store.pool.begin())
                .map_err(|_| StorageError::Unavailable)?;
            runtime.block_on(guard(&mut tx, &inner))?;
            let _lease = inner
                .roots
                .state
                .directory("staging-cleanup", true)?
                .lock()?;
            let mut cursor = match cursor {
                Some(cursor) => cursor,
                None => CleanupCursor {
                    binding: inner.binding.clone(),
                    epoch: inner.settings.epoch,
                    directory: Dir::read_from(&*inner.roots.staging.fd)
                        .map_err(|_| StorageError::Unavailable)?,
                },
            };
            let mut page = CleanupPage {
                examined: 0,
                removed: 0,
                retained: 0,
                next: None,
            };
            let mut end = false;
            while page.examined < limit {
                let Some(entry) = cursor.directory.read() else {
                    end = true;
                    break;
                };
                let entry = entry.map_err(|_| StorageError::Unavailable)?;
                let name = entry
                    .file_name()
                    .to_str()
                    .map_err(|_| StorageError::UnsupportedLayout)?;
                if matches!(name, "." | "..") {
                    continue;
                }
                page.examined += 1;
                if !token(name)
                    || runtime.block_on(protected(&mut tx, &inner.settings.resource, name))?
                {
                    page.retained += 1;
                    continue;
                }
                let Some(version) =
                    inner
                        .roots
                        .staging
                        .version(name, false, inner.settings.max_file_bytes)?
                else {
                    continue;
                };
                let connection = std::cell::RefCell::new(&mut *tx);
                let still_owned = || {
                    let mut connection = connection.borrow_mut();
                    runtime
                        .block_on(ControlStore::recovery_ownership_in(
                            &mut connection,
                            inner.settings.epoch,
                        ))
                        .map(|_| ())
                        .map_err(|_| StorageError::StaleOwner)
                };
                if version.kind == Kind::Directory {
                    let tree = capture_tree(
                        &inner.roots.staging,
                        name,
                        max_tree_entries,
                        8_388_608,
                        inner.settings.max_file_bytes,
                        false,
                    )?;
                    staged_tree::discard(
                        &inner.roots,
                        &tree,
                        inner.observer.as_deref(),
                        &still_owned,
                    )?;
                } else {
                    still_owned()?;
                    inner.roots.staging.remove(name, &version)?;
                    if let Some(observer) = &inner.observer {
                        observer.reached(StoragePoint::ArtifactRemoved)?;
                    }
                }
                page.removed += 1;
            }
            runtime
                .block_on(tx.commit())
                .map_err(|_| StorageError::Unavailable)?;
            if !end {
                page.next = Some(cursor);
            }
            Ok(page)
        })
        .await
    }
}
