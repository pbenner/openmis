//! Disposable fixture process: a descendant holds a writable descriptor and waits
//! for a release marker. Used only to verify kernel process-namespace exclusion.
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() < 2 {
        return Err("An explicit absolute fixture output directory is required".into());
    }
    let root = PathBuf::from(&args[1]);
    if !root.is_absolute() || !root.is_dir() {
        return Err("Invalid fixture directory".into());
    }
    if args.len() == 3 && args[2] == "--child" {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(root.join("held-file"))?;
        file.write_all(b"original")?;
        file.sync_all()?;
        fs::write(root.join("ready"), std::process::id().to_string())?;
        let deadline = Instant::now() + Duration::from_secs(120);
        while !root.join("release").exists() {
            if Instant::now() >= deadline {
                return Err("Fixture release deadline exceeded".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        file.write_all(b"stale-write")?;
        file.sync_all()?;
    } else {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(&root)
            .arg("--child")
            .spawn()?;
        if !child.wait()?.success() {
            return Err("Fixture descendant failed".into());
        }
    }
    Ok(())
}
