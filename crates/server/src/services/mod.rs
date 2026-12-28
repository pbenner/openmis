//! Application services bridge native adapters, coordination and public contracts.
//! HTTP handlers contain transport checks; native readers retain authorization and
//! publication ownership. No deployment paths or credentials belong here.
pub mod commands;
pub mod definitions;
pub mod input;
pub mod native;
pub mod records;
pub mod representation;

pub mod compatibility;

pub mod dataset_files;
