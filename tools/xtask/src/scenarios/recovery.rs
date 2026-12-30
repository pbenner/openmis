//! Public native recovery/collaboration requires its own explicit isolated bindings.
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) fn collaboration(browser: bool) -> Result<(), String> {
    let path = std::env::var_os("OPENMIS_COLLABORATION_SETTINGS")
        .map(PathBuf::from)
        .ok_or("Explicit private OPENMIS_COLLABORATION_SETTINGS required")?;
    execute(&path, None, None, browser)
}
pub(crate) fn run(settings: &Path, case: &str, report: Option<&Path>) -> Result<(), String> {
    execute(settings, Some(case), report, false)
}
fn execute(
    path: &Path,
    recovery: Option<&str>,
    report: Option<&Path>,
    browser: bool,
) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Absolute collaboration settings required".into());
    }
    let config: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(path, 1_048_576)?)
            .map_err(|_| "Invalid collaboration settings")?;
    if config["format"] != "openmis.collaboration-scenarios/1" || config["fixture_only"] != true {
        return Err("Explicit isolated public collaboration/recovery bindings required".into());
    }
    let python = config["python"]
        .as_str()
        .ok_or("Explicit Python interpreter required")?;
    if !Path::new(python).is_absolute() {
        return Err("Absolute Python interpreter required".into());
    }
    if report.is_some_and(|p| !p.is_absolute() || p.exists()) {
        return Err("A fresh absolute public recovery report is required".into());
    }
    let mut command = Command::new(python);
    command
        .arg(crate::workspace_root(None)?.join("tools/collaboration_scenarios.py"))
        .arg("--settings")
        .arg(path)
        .stdin(Stdio::null());
    if let Some(case) = recovery {
        command.arg("--recovery").arg(case);
    }
    if let Some(report) = report {
        command.arg("--report").arg(report);
    }
    if browser {
        command.arg("--browser");
    }
    if command
        .status()
        .map_err(|_| "Public collaboration/recovery executor unavailable")?
        .success()
    {
        Ok(())
    } else {
        Err("Public collaboration/recovery scenario failed; no acceptance claimed".into())
    }
}
