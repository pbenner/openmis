use super::Fixture;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn q03_one_binary_resolves_two_installations_from_unrelated_directory() {
    let first = Fixture::new();
    let second = Fixture::new();
    let app = first.root.join("app");
    fs::create_dir(&app).unwrap();
    let binary = app.join("openmis-server");
    fs::copy(env!("CARGO_BIN_EXE_openmis-server"), &binary).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o500)).unwrap();
    fs::set_permissions(&app, fs::Permissions::from_mode(0o500)).unwrap();
    for fixture in [&first, &second] {
        let output = Command::new(&binary)
            .current_dir(std::env::temp_dir())
            .args(["config", "check", "--config"])
            .arg(&fixture.file)
            .envs(fixture.input().environment)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            value["storage"]["committed_root"],
            fixture.root.join("native").to_str().unwrap()
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("secret-value"));
    }
    fs::set_permissions(&app, fs::Permissions::from_mode(0o700)).unwrap();
}
