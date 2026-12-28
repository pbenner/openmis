//! Integration entry point. Register real compatibility/recovery suites here as added.

mod support;

#[test]
fn native_reference_evidence_is_available() {
    support::reference_manifest().expect("Native integration prerequisites are unavailable");
    // This prerequisite check is intentionally not a native compatibility assertion.
}
