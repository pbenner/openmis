//! Trusted mutable-file publication components. Native catalog preparation is
//! separate from bounded byte staging and HTTP request decoding. Deployment
//! supplies every resource and verified auxiliary identity explicitly.
mod catalog;
mod verification;
pub use verification::AfsCatalogVerification;
mod reads;
mod revisions;
pub use catalog::{
    AfsCatalog, AfsCatalogPlan, AfsCatalogSettings, AuxiliaryParticipant, OwnerSelection,
};
pub use reads::{
    AfsBrowse, AfsReadServices, AfsReadSettings, BrowseCursor, ObservedFiles, ObservedPage,
    OpenedFile, OwnerView, ResolvedEntry, ResolvedFile,
};
pub use revisions::file_revision;
mod staging;
pub use staging::{AfsStager, AfsStagingSettings, StagedAfsCommand, StagingObservation};

pub(crate) mod worker;
pub use worker::{AfsWorkerDependencies, AfsWorkerSettings, PathinfoSettings};
