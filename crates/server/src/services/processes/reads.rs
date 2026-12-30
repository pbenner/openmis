//! Bounded authorized pagination and receipt visibility across workspace moves.
use super::{Error, ProcessAccess, ProcessServices, ProposalPreviews, representation};
use crate::services::records::{Page, PageRequest, page_info};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    operation::{OperationError, OperationRecord},
    processes::ProcessHead,
};
use openmis_domain::authorization::Action;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

const MAX_SCAN: usize = 1024;
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    revision: String,
    after: String,
}
fn cursor(e: OperationError) -> Error {
    match e {
        OperationError::Invalid => Error::Invalid,
        OperationError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
impl<A: ProcessAccess, P: ProposalPreviews> ProcessServices<A, P> {
    pub(super) async fn authorized_head(
        &self,
        actor: &str,
        id: &str,
        revision: Option<&str>,
        now: i64,
    ) -> Result<ProcessHead, Error> {
        let head = self
            .control
            .process_heads(None, Some(id), 1)
            .await?
            .pop()
            .ok_or(Error::NotFound)?;
        self.access
            .authorize(actor, &head.workspace, Action::Read, now)
            .await?;
        if let Some(rev) = revision
            && rev != head.revision
        {
            let workspace = self.control.process_revision_workspace(id, rev).await?;
            self.access
                .authorize(actor, &workspace, Action::Read, now)
                .await?;
        }
        Ok(head)
    }
    pub async fn list(
        &self,
        actor: &str,
        page: PageRequest,
        now: i64,
    ) -> Result<Page<dto::ProcessPage>, Error> {
        if !(1..=200).contains(&page.limit) || actor.is_empty() || actor.len() > 512 {
            return Err(Error::Invalid);
        }
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, self.list_in(actor, page, now))
            .await
            .map_err(|_| Error::Unavailable)?
    }
    async fn list_in(
        &self,
        actor: &str,
        page: PageRequest,
        now: i64,
    ) -> Result<Page<dto::ProcessPage>, Error> {
        let revision = self.control.process_read_revision().await?;
        let query = json!({"route":"processes","limit":page.limit});
        let mut after = match page.cursor {
            None => None,
            Some(token) => {
                let c: Checkpoint = serde_json::from_value(
                    self.control
                        .resolve_read_cursor(actor, &query, &token)
                        .await
                        .map_err(cursor)?,
                )
                .map_err(|_| Error::Unavailable)?;
                if c.revision != revision {
                    return Err(Error::StaleCursor);
                }
                Some(c.after)
            }
        };
        let mut items = Vec::new();
        let mut workspaces = Vec::new();
        let mut visibility = BTreeMap::new();
        let mut scanned = 0;
        let mut bytes = 0;
        let has_more = 'scan: loop {
            if scanned >= MAX_SCAN {
                return Err(Error::Capacity);
            }
            let rows = self
                .control
                .process_heads(after.as_deref(), None, 64)
                .await?;
            let exhausted = rows.len() < 64;
            for head in rows {
                scanned += 1;
                after = Some(head.id.clone());
                let key = (head.workspace.kind.clone(), head.workspace.id.clone());
                let allowed = if let Some(allowed) = visibility.get(&key) {
                    *allowed
                } else {
                    let allowed = match self
                        .access
                        .authorize(actor, &head.workspace, Action::Read, now)
                        .await
                    {
                        Ok(()) => true,
                        Err(Error::NotFound | Error::Forbidden) => false,
                        Err(e) => return Err(e),
                    };
                    visibility.insert(key, allowed);
                    if allowed {
                        workspaces.push(head.workspace);
                    }
                    allowed
                };
                if !allowed {
                    continue;
                }
                if items.len() == page.limit as usize {
                    break 'scan true;
                }
                let record = self
                    .control
                    .process_definition(&head.id, Some(&head.revision))
                    .await?;
                let item = representation::definition(&record)?;
                bytes += item.to_json().map_err(|_| Error::Unavailable)?.len();
                if bytes > MAX_RESPONSE {
                    return Err(Error::Capacity);
                }
                items.push(item);
            }
            if exhausted {
                break false;
            }
        };
        // A continuation is issued only after finding another visible record.
        let next = if has_more {
            let c = Checkpoint {
                revision: revision.clone(),
                after: items.last().ok_or(Error::Unavailable)?.id.0.clone(),
            };
            Some(
                self.control
                    .save_read_cursor(
                        actor,
                        &query,
                        &serde_json::to_value(c).map_err(|_| Error::Unavailable)?,
                    )
                    .await
                    .map_err(cursor)?,
            )
        } else {
            None
        };
        for workspace in workspaces {
            self.access
                .authorize(actor, &workspace, Action::Read, now)
                .await?;
        }
        if self.control.process_read_revision().await? != revision {
            return Err(Error::Unavailable);
        }
        let value = dto::ProcessPage {
            items,
            page: page_info(next),
        };
        if value.to_json().map_err(|_| Error::Unavailable)?.len() > MAX_RESPONSE {
            return Err(Error::Capacity);
        }
        Ok(Page { value, revision })
    }
    pub(super) async fn visible_in(
        &self,
        actor: &str,
        record: &OperationRecord,
        now: i64,
    ) -> Result<bool, Error> {
        if !matches!(
            record.operation_id.as_str(),
            "create_process" | "update_process" | "publish_process"
        ) {
            return Ok(false);
        }
        let Some(identity) = &record.result_identity else {
            return Ok(false);
        };
        if identity.get("kind").and_then(|v| v.as_str()) != Some("process") {
            return Ok(false);
        }
        let (Some(id), Some(rev)) = (
            identity.get("id").and_then(|v| v.as_str()),
            identity.get("revision").and_then(|v| v.as_str()),
        ) else {
            return Ok(false);
        };
        let before = self.control.process_read_revision().await?;
        match self.authorized_head(actor, id, Some(rev), now).await {
            Ok(_) => {}
            Err(Error::NotFound | Error::Forbidden) => return Ok(false),
            Err(e) => return Err(e),
        }
        if self.control.process_read_revision().await? != before {
            return Err(Error::Unavailable);
        }
        Ok(true)
    }
    pub async fn receipt_visible(
        &self,
        actor: &str,
        record: &OperationRecord,
        now: i64,
    ) -> Result<bool, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, self.visible_in(actor, record, now))
            .await
            .map_err(|_| Error::Unavailable)?
    }
}
