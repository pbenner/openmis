//! Release-pinned lifecycle planning. Graph inputs must come from the complete,
//! locked native neighborhood; a selection alone is never permission to write.
mod graph;
pub use super::mutations::lifecycle::{LifecycleCommand, LifecycleWriter, PlannedLifecycle};
pub use graph::{DeletionGraph, LifecycleNode, LifecycleSelection};
