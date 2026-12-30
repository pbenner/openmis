//! Explicit checkout build entry point; no deployment paths are inferred.
use std::{path::Path, process::Command};

pub struct BuildTools<'a> {
    pub tauri: &'a Path,
    pub python: &'a Path,
    pub appimage_runtime: Option<&'a Path>,
}

pub fn build(
    root: &Path,
    format: &str,
    output: &Path,
    ui_bundle: &Path,
    build_directory: &Path,
    tools: BuildTools<'_>,
) -> Result<(), String> {
    for path in [root, output, ui_bundle, build_directory, tools.tauri]
        .into_iter()
        .chain(tools.appimage_runtime)
    {
        if !path.is_absolute() {
            return Err("Desktop build paths must be absolute".into());
        }
    }
    let mut command = Command::new(tools.python);
    command
        .arg(root.join("tools/build_desktop.py"))
        .arg("--root")
        .arg(root)
        .arg("--format")
        .arg(format)
        .arg("--output")
        .arg(output)
        .arg("--ui-bundle")
        .arg(ui_bundle)
        .arg("--build-directory")
        .arg(build_directory)
        .arg("--tauri")
        .arg(tools.tauri);
    if let Some(runtime) = tools.appimage_runtime {
        command.arg("--appimage-runtime").arg(runtime);
    }
    let status = command
        .status()
        .map_err(|e| format!("Could not start desktop builder: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Desktop build failed; inspect the builder diagnostic and build.log. No graphical acceptance was produced.".into())
    }
}
