//! A native dataset creation notification is a separate legacy participant.
//! Trusted callers authorize and plan the corresponding main-database creation,
//! persist both plans, then apply/prepare them under one coordinator decision.
use super::{AuxiliaryIdentity, AuxiliaryKind, StorageError};
use crate::openbis_7_0::mutations::{
    MutationError,
    identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
    transaction::TransactionSeal,
};
use serde_json::{Value, json};
use sqlx::PgConnection;

pub struct DatasetCreatedNotification {
    identity: AuxiliaryIdentity,
    id: i64,
    process_id: String,
    code: String,
    sequence: Option<SequencePreview>,
    allocated: Vec<String>,
    seal: TransactionSeal,
    applied: Option<Value>,
}
fn failure(error: StorageError) -> MutationError {
    match error {
        StorageError::Unavailable => MutationError::Unavailable,
        _ => MutationError::Unsupported,
    }
}
impl DatasetCreatedNotification {
    /// Validate the durable allocation after participant resolution, without
    /// replaying creation or allocating another native message.
    pub async fn verify_in(
        c: &mut PgConnection,
        identity: &AuxiliaryIdentity,
        id: i64,
        process: &str,
        code: &str,
        committed: bool,
    ) -> Result<bool, MutationError> {
        identity.verify_in(c).await.map_err(failure)?;
        let row: Option<(String, String, Value, String, bool)> = sqlx::query_as("SELECT type,description,meta_data,process_id,consumption_timestamp IS NULL FROM messages WHERE id=$1")
            .bind(id).fetch_optional(c).await.map_err(|_|MutationError::Unavailable)?;
        if !committed {
            return Ok(row.is_none());
        }
        Ok(row
            == Some((
                "openbis.common.dataSetCreated".into(),
                format!("Created [{code}] data sets"),
                json!({"dataSetCodes":["java.util.ArrayList",[code]]}),
                process.into(),
                true,
            )))
    }
    pub async fn prepare_in(
        c: &mut PgConnection,
        identity: AuxiliaryIdentity,
        code: &str,
    ) -> Result<Self, MutationError> {
        if identity.kind != AuxiliaryKind::Messages
            || code.is_empty()
            || code.len() > 256
            || code.chars().any(char::is_control)
        {
            return Err(MutationError::Invalid);
        }
        identity.verify_in(c).await.map_err(failure)?;
        let sequence = preview_sequence_in(c, NativeSequence::Message, 1).await?;
        let id = sequence.values()[0];
        let process_id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
            .fetch_one(&mut *c)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        let allocated = vec![
            format!("native-message:{id}"),
            format!("native-message-process:{process_id}"),
        ];
        let seal = TransactionSeal::capture(c).await?;
        Ok(Self {
            identity,
            id,
            process_id,
            code: code.into(),
            sequence: Some(sequence),
            allocated,
            seal,
            applied: None,
        })
    }
    pub fn id(&self) -> i64 {
        self.id
    }
    pub fn process_id(&self) -> &str {
        &self.process_id
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied.is_some() {
            return Err(MutationError::Changed);
        }
        self.identity.verify_in(c).await.map_err(failure)?;
        self.sequence
            .take()
            .ok_or(MutationError::Changed)?
            .consume_in(c)
            .await?;
        let metadata = json!({"dataSetCodes":["java.util.ArrayList",[self.code]]});
        sqlx::query("INSERT INTO messages(id,type,description,meta_data,process_id) VALUES($1,'openbis.common.dataSetCreated',$2,$3,$4)").bind(self.id).bind(format!("Created [{}] data sets",self.code)).bind(metadata).bind(&self.process_id).execute(&mut *c).await.map_err(|_|MutationError::Unavailable)?;
        self.applied = Some(self.row(c).await?);
        Ok(())
    }
    pub async fn recheck_in(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        self.identity.verify_in(c).await.map_err(failure)?;
        if self.applied.as_ref() != Some(&self.row(c).await?) {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
    async fn row(&self, c: &mut PgConnection) -> Result<Value, MutationError> {
        sqlx::query_scalar("SELECT to_jsonb(m) FROM messages m WHERE id=$1")
            .bind(self.id)
            .fetch_optional(c)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Changed)
    }
}
