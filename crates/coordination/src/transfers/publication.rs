//! Bind one finalization operation and advance transfer visibility in the same
//! control transaction as its verified receipt. Byte/native verification remains
//! the concrete mutation worker's responsibility (T101/T102).
use super::*;
use crate::operation::{OperationRecord, Outcome};
use openmis_domain::transfer::Event;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checksum {
    file_key: String,
    sha256: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finalize {
    manifest_revision: String,
    file_checksums: Vec<Checksum>,
}
pub(super) async fn request(
    c: &mut PgConnection,
    op: &OperationRecord,
    t: &Transfer,
) -> Result<BTreeMap<String, String>, Error> {
    let target = format!("transfer:{}", t.id);
    if op.operation_id != "finalize_transfer"
        || op.target != target
        || op.principal != t.principal
        || !op.targets.contains(&target)
        || !op.publication_scopes.contains(&target)
    {
        return Err(Error::Invalid);
    }
    let identity: operation::RequestIdentity =
        serde_json::from_str(op.request_body.as_deref().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
    let payload: Finalize = serde_json::from_value(identity.payload).map_err(|_| Error::Invalid)?;
    if payload.manifest_revision != t.manifest_revision
        || payload.file_checksums.len() != t.manifest.files().len()
    {
        return Err(Error::Precondition);
    }
    let mut checksums = BTreeMap::new();
    for checksum in payload.file_checksums {
        digest(&checksum.sha256)?;
        if checksums
            .insert(checksum.file_key, checksum.sha256)
            .is_some()
        {
            return Err(Error::Invalid);
        }
    }
    let verified: Option<Value> = sqlx::query_scalar(
        "SELECT checksums FROM openmis_control.transfer_verification WHERE transfer_id=$1",
    )
    .bind(&t.id)
    .fetch_optional(c)
    .await
    .map_err(fail)?;
    if verified != Some(serde_json::to_value(&checksums).map_err(|_| Error::Invalid)?) {
        return Err(Error::Precondition);
    }
    Ok(checksums)
}
impl ControlStore {
    /// Called by the admitted worker before preparation, with native permission
    /// locks retained. A different finalization cannot replace this operation.
    pub async fn bind_transfer_operation(
        &self,
        id: &str,
        epoch: i64,
        now: i64,
    ) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(fail)?;
        crate::participant::lock_operation(&mut tx, id, epoch, false)
            .await
            .map_err(|_| Error::StaleOwner)?;
        let op = operation::load(&mut tx, id)
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::NotFound)?;
        if !op.coordinated || op.decision.is_some() || op.cancel_requested || op.state.terminal() {
            return Err(Error::Precondition);
        }
        let transfer_id = op.target.strip_prefix("transfer:").ok_or(Error::Invalid)?;
        let t = reads::locked(&mut tx, &op.principal, transfer_id).await?;
        request(&mut tx, &op, &t).await?;
        if t.operation_id.as_deref() == Some(id) && t.state == State::Publishing {
            return Ok(());
        }
        if now < t.created_at || now >= t.expires_at {
            return Err(Error::Expired);
        }
        t.state
            .apply(Event::PublicationStarted)
            .map_err(|_| Error::Precondition)?;
        sqlx::query("UPDATE openmis_control.transfer SET state='publishing',operation_id=$2,version=version+1 WHERE id=$1").bind(&t.id).bind(id).execute(&mut *tx).await.map_err(fail)?;
        tx.commit().await.map_err(fail)
    }
}
pub(super) async fn bound(
    c: &mut PgConnection,
    op: &OperationRecord,
) -> Result<Option<Transfer>, Error> {
    sqlx::query("SELECT * FROM openmis_control.transfer WHERE operation_id=$1 FOR UPDATE")
        .bind(&op.id)
        .fetch_optional(c)
        .await
        .map_err(fail)?
        .as_ref()
        .map(reads::decode)
        .transpose()
}
pub(crate) async fn check_commit_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), Error> {
    if op.operation_id != "finalize_transfer" {
        return Ok(());
    }
    let t = bound(c, op).await?.ok_or(Error::Invalid)?;
    if t.state != State::Publishing {
        return Err(Error::Precondition);
    }
    let checksums = request(c, op, &t).await?;
    let result: Value =
        serde_json::from_str(body.ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
    let value = &result["value"];
    let expected_files:Vec<_>=t.manifest.files().iter().map(|f|json!({"file_key":f.file_key,"logical_path":f.logical_path,"size_bytes":f.size_bytes.to_string(),"first_chunk_index":f.first_chunk_index.to_string(),"chunk_count":f.chunk_count.to_string(),"sha256":checksums[&f.file_key]})).collect();
    let received_chunks = t.manifest.chunk_count().to_string();
    if result["kind"] != "transfer"
        || value["id"] != t.id
        || value["revision"] != t.manifest_revision
        || value["state"] != "committed"
        || value["target"] != t.identity["target"]
        || value["files"] != json!(expected_files)
        || value["received_chunks"].as_str() != Some(received_chunks.as_str())
        || value["chunk_bytes"] != openmis_domain::transfer::CHUNK_BYTES
        || value["operation_id"] != op.id
        || identity != Some(&json!({"kind":"transfer","id":t.id}))
    {
        return Err(Error::Invalid);
    }
    let expires =
        chrono::DateTime::parse_from_rfc3339(value["expires_at"].as_str().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
    if expires.timestamp() != t.expires_at
        || expires.timestamp_subsec_nanos() != 0
        || result.as_object().is_none_or(|o| o.len() != 2)
        || value.as_object().is_none_or(|o| o.len() != 10)
    {
        return Err(Error::Invalid);
    }
    resources(op, &t, &value["published_resources"])?;
    let intent = result_intent::read(c, &op.id)
        .await?
        .ok_or(Error::Precondition)?;
    if intent.transfer_id != t.id
        || serde_json::to_value(&intent.resources).map_err(|_| Error::Invalid)?
            != value["published_resources"]
    {
        return Err(Error::Invalid);
    }
    if intent.format == AFS_PUBLICATION_FORMAT {
        let changes = crate::file_identities::intent_in(c, &op.id)
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Precondition)?;
        if changes.len() != intent.resources.len()
            || t.identity["target"]["kind"] == "dataset_registration"
        {
            return Err(Error::Invalid);
        }
        for (change, resource) in changes.iter().zip(&intent.resources) {
            let after = change.after.as_ref().ok_or(Error::Invalid)?;
            let replacing = t.identity["target"]["kind"] == "entity_file_replacement";
            if resource.kind != PublishedKind::EntityFile
                || after.id != resource.id
                || after.resource != t.resource
                || after.owner.kind != t.owner.kind
                || after.owner.id != t.owner.id
                || change.before.is_some() != replacing
            {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(())
}
pub(super) fn resources(op: &OperationRecord, t: &Transfer, value: &Value) -> Result<(), Error> {
    let resources = value.as_array().ok_or(Error::Invalid)?;
    let dataset = t.identity["target"]["kind"] == "dataset_registration";
    let replacement = t.identity["target"]["kind"] == "entity_file_replacement";
    if resources.len() != if dataset { 1 } else { t.manifest.files().len() } {
        return Err(Error::Invalid);
    }
    let mut ids = BTreeSet::new();
    for resource in resources {
        let id = resource["id"].as_str().ok_or(Error::Invalid)?;
        identifier(id)?;
        if resource.as_object().is_none_or(|o| o.len() != 2)
            || !ids.insert(id)
            || resource["kind"] != if dataset { "dataset" } else { "entity_file" }
            || (replacement && resource["id"] != t.identity["target"]["file_id"])
            || (!replacement && !op.allocated_ids.iter().any(|i| i == id))
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}
pub(crate) async fn publish_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    outcome: Outcome,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), Error> {
    if op.operation_id != "finalize_transfer" {
        return Ok(());
    }
    let Some(t) = bound(c, op).await? else {
        return if outcome == Outcome::Abort {
            Ok(())
        } else {
            Err(Error::Invalid)
        };
    };
    let event = if outcome == Outcome::Commit {
        check_commit_in(c, op, body, identity).await?;
        let result: Value =
            serde_json::from_str(body.ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
        sqlx::query("INSERT INTO openmis_control.transfer_publication(transfer_id,operation_id,resources,published_at) VALUES($1,$2,$3,clock_timestamp())")
            .bind(&t.id).bind(&op.id).bind(&result["value"]["published_resources"])
            .execute(&mut *c).await.map_err(fail)?;
        Event::Published
    } else {
        super::stopping::aborted_event(c, &t, op).await?
    };
    progress::transition(c, &t, event).await
}
