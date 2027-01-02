//! Application services bridge native adapters, coordination and public contracts.
//! HTTP handlers contain transport checks; native readers retain authorization and
//! publication ownership. No deployment paths or credentials belong here.
pub mod access;
pub mod access_mutations;
pub mod commands;
pub mod definitions;
pub mod files;
pub mod input;
pub mod model_apply;
pub mod model_preview;
pub mod model_reads;
pub mod model_source;
pub mod native;
pub mod payload;
pub mod processes;
pub mod proposals;
pub mod records;
pub mod representation;

pub mod compatibility;

pub mod dataset_files;

pub mod chunks;
pub mod process_guidance;
pub mod transfers;

pub mod entity_files;
pub mod file_commands;
pub mod file_mutations;
pub mod file_submissions;
pub mod snapshots;
pub mod standalone;
pub mod transfer_cleanup;
pub mod transfer_publication;
