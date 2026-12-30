//! Offline structural check of an explicitly selected prepared bundle.
use std::{fs, path::PathBuf};

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 1 {
        return Err("Usage: validate_model_bundle ABSOLUTE_BUNDLE_PATH".into());
    }
    let path = PathBuf::from(&args[0]);
    if !path.is_absolute() {
        return Err("Bundle path must be absolute".into());
    }
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > 64 * 1024 * 1024 {
        return Err("Bundle exceeds 64 MiB".into());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let bundle = openmis_server::model_bundle::parse(&text).map_err(|e| format!("{e:?}"))?;
    println!(
        "{} {}: structure valid; semantic validation and activation review remain required",
        bundle.package.id.0, bundle.package.version
    );
    Ok(())
}
