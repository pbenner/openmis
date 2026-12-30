//! Browser/native form acceptance, requiring explicit private fixture bindings.
use std::{
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn run() -> Result<(), String> {
    let path = std::env::var_os("OPENMIS_FORMS_SETTINGS")
        .map(std::path::PathBuf::from)
        .ok_or("Explicit private OPENMIS_FORMS_SETTINGS required")?;
    if !path.is_absolute() {
        return Err("Absolute form scenario settings required".into());
    }
    let config: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
            .map_err(|_| "Invalid form scenario settings")?;
    let python = config["python"]
        .as_str()
        .ok_or("Explicit Python interpreter required")?;
    if !Path::new(python).is_absolute() {
        return Err("Absolute Python interpreter required".into());
    }
    let status = Command::new(python)
        .arg(crate::workspace_root(None)?.join("tools/forms_scenarios.py"))
        .arg("--settings")
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .map_err(|_| "Form scenario executor unavailable")?;
    if status.success() {
        Ok(())
    } else {
        Err("Form scenario failed; no acceptance claimed".into())
    }
}
