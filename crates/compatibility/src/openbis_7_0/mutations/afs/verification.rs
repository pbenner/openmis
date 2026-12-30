//! Retained catalog facts for read-only verification after participant recovery.
//! No authorization locks, sequence access or business commands run here.
use super::*;
use crate::openbis_7_0::records::query;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CatalogState {
    owners: Vec<Value>,
    dataset: Option<Value>,
    ownership_history: Vec<Value>,
}
impl CatalogState {
    pub(super) fn observation_revision(&self) -> Result<String, MutationError> {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(&(&self.owners, &self.dataset))
            .map_err(|_| MutationError::Invalid)?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }
    pub(super) async fn capture(
        c: &mut PgConnection,
        heads: &[Head],
        code: &str,
    ) -> Result<Self, MutationError> {
        let (count,bytes):(i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(pg_column_size(h)),0)::bigint FROM data_set_relationships_history h JOIN data_all d ON d.id=h.main_data_id WHERE d.code=$1")
            .bind(code).fetch_one(&mut *c).await.map_err(database_error)?;
        if count > 4096 || bytes > 8_388_608 {
            return Err(MutationError::Unsupported);
        }
        let ownership_history=sqlx::query_scalar("SELECT to_jsonb(h) FROM data_set_relationships_history h JOIN data_all d ON d.id=h.main_data_id WHERE d.code=$1 ORDER BY h.id")
            .bind(code).fetch_all(&mut *c).await.map_err(database_error)?;
        Ok(Self {
            owners: catalog::owners(c, heads).await?,
            dataset: catalog::snapshot(c, code).await?,
            ownership_history,
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfsOwnerVerification {
    dataset_code: String,
    heads: Vec<(String, String)>,
    before: CatalogState,
    after: CatalogState,
}
impl PlannedAfsOwner {
    pub fn observation_revision(&self) -> Result<String, MutationError> {
        self.before.observation_revision()
    }
    pub fn verification(&self) -> Result<AfsOwnerVerification, MutationError> {
        Ok(AfsOwnerVerification {
            dataset_code: self.owner.id.clone(),
            heads: self
                .heads
                .iter()
                .map(|h| {
                    (
                        if h.kind == RecordKind::Objects {
                            "objects"
                        } else {
                            "collections"
                        }
                        .into(),
                        h.id.clone(),
                    )
                })
                .collect(),
            before: self.before.clone(),
            after: self.after.clone().ok_or(MutationError::Changed)?,
        })
    }
}
impl AfsOwnerVerification {
    pub fn dataset_code(&self) -> &str {
        &self.dataset_code
    }
    pub fn created_dataset(&self) -> bool {
        self.before.dataset.is_none() && self.after.dataset.is_some()
    }
    pub fn allocated_id(&self) -> Result<Option<String>, MutationError> {
        if !self.created_dataset() {
            return Ok(None);
        }
        let id = self
            .after
            .dataset
            .as_ref()
            .and_then(|v| v["dataset"]["id"].as_i64())
            .filter(|id| *id > 0)
            .ok_or(MutationError::Invalid)?;
        Ok(Some(format!("{}:{id}", NativeSequence::Dataset.name())))
    }
    /// The caller verifies participant identity and supplies a read-only,
    /// repeatable-read transaction. Exact original state is checked for abort.
    pub async fn verify_in(
        &self,
        c: &mut PgConnection,
        committed: bool,
    ) -> Result<bool, MutationError> {
        if self.heads.is_empty()
            || self.heads.len() > 2
            || self.dataset_code.is_empty()
            || self.dataset_code.len() > 512
        {
            return Err(MutationError::Invalid);
        }
        let mut heads = Vec::new();
        for (kind, id) in &self.heads {
            let kind = match kind.as_str() {
                "objects" => RecordKind::Objects,
                "collections" => RecordKind::Collections,
                _ => return Err(MutationError::Invalid),
            };
            let Some(head) = query::head(c, kind, id)
                .await
                .map_err(|_| MutationError::Unavailable)?
            else {
                return Ok(false);
            };
            heads.push(head);
        }
        if !heads.iter().any(|h| h.id == self.dataset_code) {
            return Err(MutationError::Invalid);
        }
        let actual = CatalogState::capture(c, &heads, &self.dataset_code).await?;
        Ok(&actual == if committed { &self.after } else { &self.before })
    }
}
