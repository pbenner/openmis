use super::*;
use openmis_contracts::values::Presence;
use openmis_ui::transfers::{CHUNK_BYTES, Manifest, state_label};
use serde_json::json;

fn transfer() -> dto::Transfer {
    dto::Transfer::from_json(&json!({"id":"transfer-one","revision":"manifest:1","target":{"kind":"entity_files","owner":{"kind":"objects","id":"owner"},"parent_id":null},"state":"uploading","chunk_bytes":8388608,"files":[{"file_key":"empty","logical_path":"empty ü.txt","size_bytes":"0","first_chunk_index":"0","chunk_count":"0"},{"file_key":"large","logical_path":"large.bin","size_bytes":"10737418240","first_chunk_index":"0","chunk_count":"1280"},{"file_key":"short","logical_path":"nested/short.txt","size_bytes":"7","first_chunk_index":"1280","chunk_count":"1"}],"received_chunks":"0","expires_at":"2026-12-30T10:00:00Z","published_resources":[]}).to_string()).unwrap()
}
#[test]
fn browser_manifest_maps_ten_gib_without_allocating_chunks_or_losing_empty_files() {
    let value = transfer();
    let manifest = Manifest::from_transfer(&value).unwrap();
    assert_eq!(manifest.total_bytes, 10 * 1024 * 1024 * 1024 + 7);
    assert_eq!(manifest.chunks, 1281);
    assert_eq!(manifest.files.len(), 3);
    assert_eq!(manifest.chunk(0).unwrap().size, CHUNK_BYTES);
    let last = manifest.chunk(1280).unwrap();
    assert_eq!((last.file_index, last.offset, last.size), (2, 0, 7));
    assert!(manifest.chunk(1281).is_err());
    let mut invalid = value.clone();
    invalid.files[2].first_chunk_index.0 = "1279".into();
    assert!(Manifest::from_transfer(&invalid).is_err());
    invalid = value.clone();
    invalid.files[2].logical_path = invalid.files[1].logical_path.clone();
    assert!(Manifest::from_transfer(&invalid).is_err());
    invalid = value;
    invalid.files[1].size_bytes.0 = "9007199254740992".into();
    assert!(Manifest::from_transfer(&invalid).is_err());
}
#[test]
fn received_chunks_must_match_manifest_geometry_and_exact_digest_before_resuming() {
    let manifest = Manifest::from_transfer(&transfer()).unwrap();
    let mut chunk=dto::TransferChunk::from_json(&json!({"index":"1280","file_key":"short","file_offset_bytes":"0","size_bytes":"7","sha256":"a".repeat(64),"received_at":"2026-12-29T10:00:00Z"}).to_string()).unwrap();
    assert!(manifest.check_received(&chunk).is_ok());
    chunk.file_offset_bytes.0 = "1".into();
    assert!(manifest.check_received(&chunk).is_err());
    chunk.file_offset_bytes.0 = "0".into();
    chunk.sha256 = "X".repeat(64);
    assert!(manifest.check_received(&chunk).is_err());
}
#[test]
fn transfer_outcomes_never_present_staging_or_cancellation_requests_as_publication() {
    assert_ne!(
        state_label(&dto::TransferState::Staged),
        state_label(&dto::TransferState::Committed)
    );
    let create=dto::Operation::from_json(&json!({"id":"create-one","revision":"operation:1","operation_id":"create_transfer","state":"completed","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":false,"result":{"kind":"transfer","value":transfer()}}).to_string()).unwrap();
    assert!(openmis_ui::management::outcome_description(&create).contains("not been published"));
    assert_eq!(
        openmis_ui::management::result_link(&create).unwrap().0,
        "/transfers/transfer%2Done"
    );
}

#[test]
fn published_transfer_requires_matching_resources_full_progress_and_verified_checksums() {
    let mut value = transfer();
    value.state = dto::TransferState::Committed;
    assert!(Manifest::from_transfer(&value).is_err());
    value.received_chunks.0 = "1281".into();
    value.operation_id = Presence::Present(dto::Id("publish".into()));
    for file in &mut value.files {
        file.sha256 = Presence::Present("a".repeat(64));
    }
    value.published_resources = (0..3)
        .map(|i| dto::TransferPublishedResourcesItem {
            kind: dto::TransferPublishedResourcesItemKind::EntityFile,
            id: dto::Id(format!("file-{i}")),
        })
        .collect();
    assert!(Manifest::from_transfer(&value).is_ok());
    value.published_resources[1].id = value.published_resources[0].id.clone();
    assert!(Manifest::from_transfer(&value).is_err());
}
