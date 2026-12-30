use super::*;
use crate::services::records::{Page, PageRequest, page_info};
use openmis_coordination::operation::OperationError;
use serde::{Deserialize, Serialize};
use serde_json::json;

const MAX_PAGE_BYTES: usize = 72 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    revision: String,
    after: String,
}
fn cursor(error: OperationError) -> Error {
    match error {
        OperationError::Invalid => Error::Invalid,
        OperationError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
impl<A: ProposalAccess> ProposalServices<A> {
    pub async fn list(
        &self,
        actor: &str,
        page: PageRequest,
        now: i64,
    ) -> Result<Page<dto::SchemaProposalPage>, Error> {
        if !(1..=200).contains(&page.limit) {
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
    ) -> Result<Page<dto::SchemaProposalPage>, Error> {
        self.access
            .authorize(actor, Action::Read, None, now)
            .await?;
        let revision = self.control.proposal_read_revision().await?;
        let query = json!({"route":"schema-proposals","limit":page.limit});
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
        let mut scanned = 0;
        let mut size = 0;
        let more = 'scan: loop {
            if scanned >= 1024 {
                return Err(Error::Capacity);
            }
            let rows = self
                .control
                .proposal_heads(after.as_deref(), None, 64)
                .await?;
            let done = rows.len() < 64;
            for head in rows {
                scanned += 1;
                after = Some(head.id.clone());
                let record = match self.read(actor, &head.id, Some(&head.revision), now).await {
                    Ok(r) => r,
                    Err(Error::Forbidden | Error::NotFound) => continue,
                    Err(e) => return Err(e),
                };
                if items.len() == page.limit as usize {
                    break 'scan true;
                }
                let value = representation::proposal(&record)?;
                size += value.to_json().map_err(|_| Error::Unavailable)?.len();
                if size > MAX_PAGE_BYTES {
                    return Err(Error::Capacity);
                }
                items.push(value);
            }
            if done {
                break false;
            }
        };
        let next = if more {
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
        self.access
            .authorize(actor, Action::Read, None, now)
            .await?;
        if self.control.proposal_read_revision().await? != revision {
            return Err(Error::Unavailable);
        }
        Ok(Page {
            value: dto::SchemaProposalPage {
                items,
                page: page_info(next),
            },
            revision,
        })
    }
    pub async fn receipt_visible(
        &self,
        actor: &str,
        record: &OperationRecord,
        now: i64,
    ) -> Result<bool, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            if !matches!(
                record.operation_id.as_str(),
                "create_schema_proposal"
                    | "update_schema_proposal"
                    | "check_schema_proposal_review"
            ) {
                return Ok(false);
            }
            let Some(identity) = &record.result_identity else {
                return Ok(false);
            };
            if identity.get("kind").and_then(|v| v.as_str()) != Some("schema_proposal") {
                return Ok(false);
            }
            let (Some(id), Some(rev)) = (
                identity.get("id").and_then(|v| v.as_str()),
                identity.get("revision").and_then(|v| v.as_str()),
            ) else {
                return Ok(false);
            };
            match self.read(actor, id, Some(rev), now).await {
                Ok(_) => Ok(true),
                Err(Error::NotFound | Error::Forbidden) => Ok(false),
                Err(e) => Err(e),
            }
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
