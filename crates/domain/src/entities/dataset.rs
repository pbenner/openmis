//! Dataset registration and declared storage state. None of these values proves
//! that bytes are currently readable; the storage reader must verify that.
use super::{Modification, research::Deletion, values::Properties};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub object: Option<String>,
    pub collection: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataStore {
    pub code: String,
    pub uuid: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchivingStatus {
    Available,
    Locked,
    Archived,
    UnarchivePending,
    ArchivePending,
    BackupPending,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completeness {
    Yes,
    No,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalStorage {
    pub share_id: Option<String>,
    pub location: String,
    pub size: Option<i64>,
    pub status: ArchivingStatus,
    pub complete: Completeness,
    pub locator_type: String,
    pub storage_format: String,
    pub store_term: Option<String>,
    pub present_in_archive: Option<bool>,
    pub storage_confirmation: bool,
    pub speed_hint: i32,
    pub archiving_requested: bool,
    pub unarchiving_requested: bool,
    pub h5_folders: bool,
    pub h5ar_folders: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentCopy {
    pub id: String,
    pub location_type: String,
    pub external_code: Option<String>,
    pub path: Option<String>,
    pub git_commit_hash: Option<String>,
    pub git_repository_id: Option<String>,
    pub external_system_code: String,
    pub external_system_label: Option<String>,
    pub address: String,
    pub address_type: String,
    pub created: Modification,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Storage {
    Physical(PhysicalStorage),
    Linked(Vec<ContentCopy>),
    Container,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dataset {
    pub id: String,
    pub type_code: String,
    pub owner: Owner,
    pub properties: Properties,
    pub metadata: Option<String>,
    pub revision: String,
    pub data_store: DataStore,
    pub storage: Storage,
    pub afs_data: bool,
    pub native_valid: Option<bool>,
    pub derived: bool,
    pub deletion: Deletion,
    pub created: Modification,
    pub modified: Modification,
    pub accessed_at: i64,
    pub producer_code: Option<String>,
    pub produced_at: Option<i64>,
    pub version: Option<i32>,
    pub frozen: bool,
    pub frozen_for_children: bool,
    pub frozen_for_parents: bool,
    pub frozen_for_components: bool,
    pub frozen_for_containers: bool,
}
