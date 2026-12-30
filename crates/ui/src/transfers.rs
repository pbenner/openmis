//! Browser transfer geometry and presentation are independent of file and HTTP I/O.
pub(crate) mod manifest;
pub mod staging;
pub use manifest::{
    CHUNK_BYTES, Chunk, File, MAX_SAFE_BYTES, Manifest, digest_valid, number, relative_path,
};
use openmis_contracts::dto;

pub fn state_label(state: &dto::TransferState) -> &'static str {
    match state {
        dto::TransferState::Created => "Ready for file chunks",
        dto::TransferState::Uploading => "Uploading staged content",
        dto::TransferState::Staged => "All chunks staged; publication is pending",
        dto::TransferState::Publishing => "Publishing; final outcome is pending",
        dto::TransferState::Committed => "Published successfully",
        dto::TransferState::Cancelled => "Cancelled before publication",
        dto::TransferState::Expired => "Staging expired; start a new transfer",
        dto::TransferState::Failed => "Transfer failed; inspect the recorded operation",
    }
}
pub fn link(id: &str) -> String {
    format!(
        "/transfers/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}

#[cfg(target_arch = "wasm32")]
pub mod browser;
#[cfg(target_arch = "wasm32")]
pub mod desktop;
#[cfg(target_arch = "wasm32")]
pub mod journal;

pub fn new_link(owner: &dto::EntityRef, parent: Option<&str>, dataset: bool) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("mode", if dataset { "dataset" } else { "attach" });
    query.append_pair("kind", crate::transport::records::entity_kind(&owner.kind));
    query.append_pair("owner", &owner.id.0);
    if let Some(parent) = parent {
        query.append_pair("parent", parent);
    }
    format!("/transfers/new?{}", query.finish())
}
pub fn replacement_link(file: &dto::EntityFile) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("mode", "replace")
        .append_pair("file", &file.id.0)
        .append_pair("revision", &file.revision.0);
    format!("/transfers/new?{}", query.finish())
}

#[cfg(target_arch = "wasm32")]
pub mod download;
