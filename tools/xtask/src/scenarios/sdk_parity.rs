//! Installed SDK execution requires explicit isolated native fixture bindings.
use std::{
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn run(clients: &[crate::SdkClient]) -> Result<(), String> {
    let path = std::env::var_os("OPENMIS_SDK_SETTINGS")
        .map(std::path::PathBuf::from)
        .ok_or("Explicit private OPENMIS_SDK_SETTINGS required")?;
    if !path.is_absolute() {
        return Err("Absolute SDK fixture settings required".into());
    }
    let config: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
            .map_err(|_| "Invalid SDK fixture settings")?;
    if config["format"] != "openmis.sdk-scenarios/1" || config["fixture_only"] != true {
        return Err("Explicit isolated SDK fixture bindings required".into());
    }
    let python = config["python"]
        .as_str()
        .ok_or("Explicit fixture Python interpreter required")?;
    if !Path::new(python).is_absolute() || clients.is_empty() {
        return Err("Absolute Python interpreter and selected SDK clients required".into());
    }
    let clients: Vec<&str> = clients
        .iter()
        .map(|client| match client {
            crate::SdkClient::RustAsync => "rust-async",
            crate::SdkClient::RustBlocking => "rust-blocking",
            crate::SdkClient::PythonSync => "python-sync",
            crate::SdkClient::PythonAsync => "python-async",
        })
        .collect();
    if clients
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != clients.len()
    {
        return Err("Duplicate SDK client selection".into());
    }
    let status = Command::new(python)
        .arg(crate::workspace_root(None)?.join("tools/sdk_scenarios.py"))
        .arg("--settings")
        .arg(path)
        .arg("--clients")
        .arg(clients.join(","))
        .stdin(Stdio::null())
        .status()
        .map_err(|_| "SDK fixture executor unavailable")?;
    if status.success() {
        Ok(())
    } else {
        Err("Native SDK scenario failed; no acceptance claimed".into())
    }
}
