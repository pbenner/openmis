//! Typed record presentation. Permissions and mutation validation belong to the server.
pub mod fields;
mod guidance;
mod metadata;
pub mod model;
pub mod reconcile;
#[cfg(target_arch = "wasm32")]
pub mod reconcile_view;
pub mod reconcile_workspace;
pub mod save;
mod values;

pub mod process_binding;

mod search;
