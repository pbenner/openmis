//! Typed clients for the OpenMIS public HTTP contract.
//!
//! Endpoints, credentials and budgets are supplied explicitly. Construct separate
//! clients for independent installations; clones share only their originating session.
mod client;
mod error;
pub mod helpers;
mod operations;
mod options;
mod streaming;
pub mod transfers;

#[cfg(feature = "blocking")]
pub mod blocking;

pub use client::Client;
pub use error::{Error, Result};
pub use openmis_contracts::{Wire, bundle, dto, values};
pub use operations::*;
pub use options::{ClientOptions, ConditionalMutationOptions, MutationOptions};
pub use streaming::{ByteRange, DownloadStream, UploadStream};
