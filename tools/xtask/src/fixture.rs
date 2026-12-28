//! Native-reference orchestration. The Python driver is embedded in the binary so
//! it remains available when xtask runs outside its source checkout. Configuration
//! owns every host input/output path; native distribution paths stay in the adapter.

use std::{error::Error, path::Path, process::Command};

pub(super) const NATIVE_DRIVER: &str = include_str!("../../native_fixture.py");

pub fn run(action: &str, config: Option<&Path>, python: &Path) -> Result<(), Box<dyn Error>> {
    run_driver(action, config, python, NATIVE_DRIVER, &[])
}

pub(super) fn run_driver(
    action: &str,
    config: Option<&Path>,
    python: &Path,
    driver: &str,
    extra: &[&str],
) -> Result<(), Box<dyn Error>> {
    let config = config.ok_or(
        "Set --config or OPENMIS_FIXTURE_CONFIG to an absolute fixture configuration path",
    )?;
    if !config.is_absolute() {
        return Err("Fixture configuration path must be absolute".into());
    }
    if !config.is_file() {
        return Err("Fixture configuration file is missing".into());
    }
    if !python.is_absolute() && python.components().count() != 1 {
        return Err("Python interpreter must be absolute or an executable name on PATH".into());
    }
    let status = Command::new(python)
        .args(["-c", driver, action, "--config"])
        .arg(config)
        .args(extra)
        .status()?;
    if !status.success() {
        return Err(format!(
            "Native {action} failed ({status}); no compatibility acceptance was produced"
        )
        .into());
    }
    Ok(())
}
