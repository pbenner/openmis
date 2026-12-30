//! Shared browser/Linux presentation and explicit public-API transport boundary.
#[cfg(target_arch = "wasm32")]
pub mod app;
#[cfg(target_arch = "wasm32")]
pub mod browser;
#[cfg(target_arch = "wasm32")]
pub mod desktop;
#[cfg(target_arch = "wasm32")]
pub mod pages;
pub mod state;
pub mod transport;

pub mod artifacts;
pub mod catalog;
#[cfg(target_arch = "wasm32")]
pub mod components;
pub mod forms;
pub mod history;
pub mod lifecycle;
pub mod management;
pub mod models;
pub mod processes;
pub mod proposals;
pub mod records;
pub mod relations;

pub mod files;
pub mod search;
pub mod transfers;

pub mod access;
