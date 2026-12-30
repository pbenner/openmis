//! Measured search/file scenarios require explicit private fixture bindings.
use std::{
    path::Path,
    process::{Command, Stdio},
};

fn size_bytes(size: &str) -> Result<u64, String> {
    let invalid = || {
        "Invalid file scenario size; use a positive integer followed by B, KiB, MiB or GiB"
            .to_owned()
    };
    let (digits, scale) = [
        ("GiB", 1_u64 << 30),
        ("MiB", 1 << 20),
        ("KiB", 1 << 10),
        ("B", 1),
    ]
    .into_iter()
    .find_map(|(unit, scale)| size.strip_suffix(unit).map(|digits| (digits, scale)))
    .ok_or_else(invalid)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|n| *n > 0)
        .ok_or_else(invalid)
}
pub(crate) fn run(size: &str, include_afs: bool, browser: bool) -> Result<(), String> {
    let bytes = size_bytes(size)?;
    let path = std::env::var_os("OPENMIS_FILES_SETTINGS")
        .map(std::path::PathBuf::from)
        .ok_or("Explicit private OPENMIS_FILES_SETTINGS required")?;
    if !path.is_absolute() {
        return Err("Absolute search/file scenario settings required".into());
    }
    let config: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
            .map_err(|_| "Invalid search/file scenario settings")?;
    if config["format"] != "openmis.files-scenarios/1" || config["fixture_only"] != true {
        return Err("Explicit isolated file scenario bindings required".into());
    }
    let python = config["python"]
        .as_str()
        .ok_or("Explicit Python interpreter required")?;
    if !Path::new(python).is_absolute() {
        return Err("Absolute Python interpreter required".into());
    }
    let mut command = Command::new(python);
    command
        .arg(crate::workspace_root(None)?.join("tools/files_scenarios.py"))
        .arg("--settings")
        .arg(path)
        .arg("--size-bytes")
        .arg(bytes.to_string())
        .stdin(Stdio::null());
    if include_afs {
        command.arg("--include-afs-lifecycle");
    }
    if browser {
        command.arg("--browser");
    }
    if command
        .status()
        .map_err(|_| "Search/file scenario executor unavailable")?
        .success()
    {
        Ok(())
    } else {
        Err("Search/file scenario failed; no acceptance claimed".into())
    }
}
