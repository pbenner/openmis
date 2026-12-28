//! Privileged installation operations. These are never assembled by an API replica.
//! Database evidence alone does not grant ownership: process/storage/network exclusion
//! and the complete configured participant inventory are also required.
pub(crate) mod controller;
mod database;
pub(crate) mod process;
pub use controller::{
    DatabaseTarget, FenceGuard, FenceInventory, RecoveryOwnership, StorageFenceRoots, WorkerTarget,
};
pub use database::{DatabaseFenceProof, DatabaseFenceSettings, fence_database};
pub use process::{
    ContainerFenceSettings, GenerationProcessProof, RetiredContainer, WorkerKind, retire_container,
    verify_generation,
};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceError {
    Invalid,
    Unavailable,
    UnsafePrincipal,
    WrongIdentity,
    UnaccountedRole,
    SessionsRemain,
    PreparedChanged,
    UnsafeIsolation,
    Incomplete,
    StaleOwner,
    Busy,
}
impl fmt::Display for FenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Writer fencing: {self:?}")
    }
}
impl std::error::Error for FenceError {}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn quote_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}
