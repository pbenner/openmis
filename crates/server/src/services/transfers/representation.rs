use super::*;
use openmis_coordination::transfers::PublishedResource;
use openmis_domain::transfer::State;
use serde_json::json;
use std::collections::BTreeMap;

pub(super) fn transfer(
    record: &Transfer,
    checksums: Option<&BTreeMap<String, String>>,
    resources: Option<&[PublishedResource]>,
) -> Result<dto::Transfer, Error> {
    if resources.is_some() != (record.state == State::Committed) {
        return Err(Error::Unavailable);
    }
    let files = record
        .manifest
        .files()
        .iter()
        .map(|file| {
            let mut value = json!({
                "file_key": file.file_key, "logical_path": file.logical_path,
                "size_bytes": file.size_bytes.to_string(),
                "first_chunk_index": file.first_chunk_index.to_string(),
                "chunk_count": file.chunk_count.to_string()
            });
            if let Some(checksums) = checksums {
                value["sha256"] = json!(checksums.get(&file.file_key).ok_or(Error::Unavailable)?);
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let expires = chrono::DateTime::from_timestamp(record.expires_at, 0)
        .ok_or(Error::Unavailable)?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut value = json!({
        "id": record.id, "revision": record.manifest_revision,
        "target": record.identity["target"], "state": record.state,
        "chunk_bytes": openmis_domain::transfer::CHUNK_BYTES,
        "files": files, "received_chunks": record.received_chunks.to_string(),
        "expires_at": expires, "published_resources": resources.unwrap_or_default()
    });
    if let Some(id) = &record.operation_id {
        value["operation_id"] = json!(id);
    }
    dto::Transfer::from_json(&value.to_string()).map_err(|_| Error::Unavailable)
}
