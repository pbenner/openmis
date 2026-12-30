//! Entry-point assembly, typed configuration and HTTP/worker interfaces.
pub mod auth;
pub mod catalog;
pub mod config;
pub mod http;
pub mod model_bundle;
pub mod review;
pub mod runtime;
pub mod search;
pub mod services;
pub mod worker;

#[cfg(test)]
#[path = "../tests/payload/mod.rs"]
mod payload_tests;
