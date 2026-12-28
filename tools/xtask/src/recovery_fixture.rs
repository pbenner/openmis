//! Fixture orchestration is embedded so the CLI works outside the checkout.
use std::{error::Error, path::Path};
pub fn run(
    config: Option<&Path>,
    python: &Path,
    case: &str,
    report: Option<&Path>,
) -> Result<(), Box<dyn Error>> {
    let report = report.ok_or("A fresh absolute --case-report is required")?;
    if !report.is_absolute() || report.exists() {
        return Err("Case report must be a new absolute path".into());
    }
    let script = format!(
        "import types,sys\nm=types.ModuleType('native_fixture');sys.modules[m.__name__]=m;exec({},m.__dict__)\n{}",
        serde_json::to_string(crate::fixture::NATIVE_DRIVER)?,
        include_str!("../../recovery_fixture.py")
    );
    crate::fixture::run_driver(
        "run",
        config,
        python,
        &script,
        &[
            "--case",
            case,
            "--report",
            report.to_str().ok_or("Report path must be UTF-8")?,
            "--worker",
            std::env::current_exe()?
                .to_str()
                .ok_or("Executable path must be UTF-8")?,
        ],
    )
}
