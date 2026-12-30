//! Shared sealed-transfer checks and receipt rendering for native finalizers.
use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::CommitResult, storage_participant::AssembledContent, transfers::PublishedResource,
};
use openmis_domain::transfer::State;
use std::collections::BTreeMap;

pub(super) async fn inputs(
    control: &ControlStore,
    resource: &str,
    request: &OperationRequest,
    upload: VerifiedUpload,
    now: i64,
) -> Result<(Transfer, BTreeMap<String, AssembledContent>), CoordinatorError> {
    let id = request
        .identity
        .target
        .strip_prefix("transfer:")
        .ok_or(CoordinatorError::Invalid)?;
    if request.identity.operation_id != "finalize_transfer" || id != upload.transfer.id {
        return Err(CoordinatorError::Invalid);
    }
    let transfer = control
        .transfer(&request.principal, id)
        .await
        .map_err(transfer_error)?;
    let payload = dto::FinalizeTransferRequest::from_json(&request.identity.payload.to_string())
        .map_err(|_| CoordinatorError::Invalid)?;
    if !request.identity.preconditions.is_empty()
        && request.identity.preconditions
            != BTreeMap::from([(
                "if-match".into(),
                format!("\"{}\"", transfer.manifest_revision),
            )])
    {
        return Err(CoordinatorError::Precondition);
    }
    if transfer.state != State::Staged
        || transfer.manifest_revision != payload.manifest_revision.0
        || transfer.resource != resource
        || now < transfer.created_at
        || now >= transfer.expires_at
    {
        return Err(CoordinatorError::Precondition);
    }
    let checksums: BTreeMap<_, _> = payload
        .file_checksums
        .iter()
        .map(|f| (f.file_key.clone(), f.sha256.clone()))
        .collect();
    if checksums.len() != payload.file_checksums.len()
        || control
            .transfer_checksums(&request.principal, id)
            .await
            .map_err(transfer_error)?
            .as_ref()
            != Some(&checksums)
        || upload.files.len() != transfer.manifest.files().len()
    {
        return Err(CoordinatorError::Precondition);
    }
    for file in transfer.manifest.files() {
        let content = upload
            .files
            .get(&file.file_key)
            .ok_or(CoordinatorError::Invalid)?;
        let reference = content.reference()?;
        if reference.size_bytes != file.size_bytes
            || checksums.get(&file.file_key) != Some(&reference.sha256)
        {
            return Err(CoordinatorError::Precondition);
        }
    }
    Ok((transfer, upload.files))
}
pub(super) async fn receipt(
    control: &ControlStore,
    transfer: &Transfer,
    operation_id: &str,
    resources: Vec<PublishedResource>,
) -> Result<CommitResult, CoordinatorError> {
    use serde_json::json;
    let checksums = control
        .transfer_checksums(&transfer.principal, &transfer.id)
        .await
        .map_err(transfer_error)?
        .ok_or(CoordinatorError::Precondition)?;
    let files:Vec<_>=transfer.manifest.files().iter().map(|f|json!({"file_key":f.file_key,"logical_path":f.logical_path,"size_bytes":f.size_bytes.to_string(),"first_chunk_index":f.first_chunk_index.to_string(),"chunk_count":f.chunk_count.to_string(),"sha256":checksums[&f.file_key]})).collect();
    let expires = chrono::DateTime::from_timestamp(transfer.expires_at, 0)
        .ok_or(CoordinatorError::Invalid)?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let body = json!({"kind":"transfer","value":{"id":transfer.id,"revision":transfer.manifest_revision,"target":transfer.identity["target"],"state":"committed","chunk_bytes":openmis_domain::transfer::CHUNK_BYTES,"files":files,"received_chunks":transfer.manifest.chunk_count().to_string(),"expires_at":expires,"operation_id":operation_id,"published_resources":resources}});
    let typed = dto::OperationResult::from_json(&body.to_string())
        .map_err(|_| CoordinatorError::Verification)?;
    Ok(CommitResult {
        body: typed
            .to_json()
            .map_err(|_| CoordinatorError::Verification)?,
        identity: json!({"kind":"transfer","id":transfer.id}),
    })
}
