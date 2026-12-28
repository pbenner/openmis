//! Native differential requirements. These tests are deliberately registered
//! before US1 implementation; missing executors/evidence fail, never skip.
mod handover;
mod native_reads;
mod record_roundtrip;
mod support;

#[path = "../support/mod.rs"]
mod reference;
