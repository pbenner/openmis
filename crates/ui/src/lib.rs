//! Shared browser/Linux presentation and explicit public-API transport boundary.
#[cfg(target_arch = "wasm32")]
pub mod app;
#[cfg(target_arch = "wasm32")]
pub mod browser;
#[cfg(target_arch = "wasm32")]
pub mod pages;
pub mod state;
pub mod transport;

pub mod management;
