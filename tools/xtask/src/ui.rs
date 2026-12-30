//! Execute shared scenarios with explicit private fixture and environment inputs.
use std::{path::Path, process::Command};

pub fn run(
    client: &str,
    suite: &str,
    settings: Option<&Path>,
    environment: Option<&str>,
    case: Option<&str>,
    report: Option<&Path>,
) -> Result<(), String> {
    let path = settings
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("OPENMIS_DESKTOP_SETTINGS").map(std::path::PathBuf::from))
        .ok_or("Explicit private OPENMIS_DESKTOP_SETTINGS or --settings is required")?;
    if !path.is_absolute() {
        return Err("Graphical fixture settings must be an absolute path".into());
    }
    let value: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
            .map_err(|_| "Invalid graphical fixture settings")?;
    let python = value["python"]
        .as_str()
        .ok_or("An explicit Python interpreter is required")?;
    if !Path::new(python).is_absolute() {
        return Err("Graphical fixture Python must be an absolute path".into());
    }
    let root = crate::workspace_root(None)?;
    let mut command = Command::new(python);
    command
        .arg(root.join("tools/ui_scenarios.py"))
        .args(["--client", client, "--suite", suite])
        .arg("--settings")
        .arg(path)
        .stdin(std::process::Stdio::null());
    for (flag, value) in [("--environment", environment), ("--case", case)] {
        if let Some(value) = value {
            command.args([flag, value]);
        }
    }
    if let Some(report) = report {
        command.arg("--report").arg(report);
    }
    if command
        .status()
        .map_err(|_| "Graphical executor could not start")?
        .success()
    {
        Ok(())
    } else {
        Err(
            "Graphical scenario failed; no acceptance claimed. Inspect its evidence directory."
                .into(),
        )
    }
}
