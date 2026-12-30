use super::*;

/// Trusted worker input only. The versioned server adapter validates this
/// document's contents and uses them for read-only native recovery verification.
/// Neither a client-supplied receipt nor this intent grants publication authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationIntent {
    pub transfer_id: String,
    pub resources: Vec<PublishedResource>,
    pub format: String,
    pub verification: Value,
}
pub(super) async fn read(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<PublicationIntent>, Error> {
    let document: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.transfer_result_intent WHERE operation_id=$1",
    )
    .bind(id)
    .fetch_optional(c)
    .await
    .map_err(fail)?;
    document
        .map(|v| serde_json::from_value(v).map_err(|_| Error::Unavailable))
        .transpose()
}
impl ControlStore {
    pub async fn stage_transfer_publication(
        &self,
        operation_id: &str,
        epoch: i64,
        intent: &PublicationIntent,
    ) -> Result<(), Error> {
        if intent.format.is_empty()
            || intent.format.len() > 128
            || !intent
                .format
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b'/'))
            || !intent.verification.is_object()
        {
            return Err(Error::Invalid);
        }
        let value = serde_json::to_value(intent).map_err(|_| Error::Invalid)?;
        if !json_valid(&value) || value.to_string().len() > 4_194_304 {
            return Err(Error::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(fail)?;
        crate::participant::lock_operation(&mut tx, operation_id, epoch, false)
            .await
            .map_err(|_| Error::StaleOwner)?;
        let op = operation::load(&mut tx, operation_id)
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::NotFound)?;
        if !op.coordinated
            || op.operation_id != "finalize_transfer"
            || op.decision.is_some()
            || op.cancel_requested
            || op.state.terminal()
        {
            return Err(Error::Precondition);
        }
        let transfer = publication::bound(&mut tx, &op)
            .await?
            .ok_or(Error::Precondition)?;
        if transfer.id != intent.transfer_id || transfer.state != State::Publishing {
            return Err(Error::Precondition);
        }
        publication::request(&mut tx, &op, &transfer).await?;
        publication::resources(
            &op,
            &transfer,
            &serde_json::to_value(&intent.resources).map_err(|_| Error::Invalid)?,
        )?;
        sqlx::query("INSERT INTO openmis_control.transfer_result_intent(operation_id,transfer_id,document) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(operation_id).bind(&intent.transfer_id).bind(value).execute(&mut *tx).await.map_err(fail)?;
        if read(&mut tx, operation_id).await?.as_ref() != Some(intent) {
            return Err(Error::Conflict);
        }
        tx.commit().await.map_err(fail)
    }
    /// Trusted worker/recovery read; never expose private adapter documents on a
    /// public operation or transfer route. Public IDs have a separate scoped read.
    pub async fn transfer_publication_intent(
        &self,
        operation_id: &str,
    ) -> Result<Option<PublicationIntent>, Error> {
        identifier(operation_id)?;
        let mut connection = self.pool.acquire().await.map_err(fail)?;
        read(&mut connection, operation_id).await
    }
}
