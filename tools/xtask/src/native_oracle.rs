//! Execute the synthetic native seed and retain actual observations for comparison.

use std::{error::Error, path::Path};

const ORACLE: &str = include_str!("../../native_oracle.py");
const SEED: &str = include_str!("../../../fixtures/openbis-7.0.0/seed.json");

pub fn run(config: Option<&Path>, python: &Path, profile: &str) -> Result<(), Box<dyn Error>> {
    if profile != "acceptance" {
        return Err("Unknown native seed profile; expected acceptance".into());
    }
    let script = format!(
        "NATIVE_SEED_DEFINITION = {}\n{ORACLE}\n{}",
        serde_json::to_string(SEED)?,
        crate::fixture::NATIVE_DRIVER
    );
    crate::fixture::run_driver("seed", config, python, &script, &["--profile", profile])
}
