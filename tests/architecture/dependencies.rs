use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn check(dependency: &str, source: &str) -> (bool, String) {
    let root: PathBuf = std::env::temp_dir().join(format!(
        "openmis-architecture-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(root.join("crates/domain/src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = ['crates/domain']\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/domain/Cargo.toml"),
        format!(
            "[package]\nname = 'openmis-domain'\nversion = '0.1.0'\n[dependencies]\n{dependency}\n"
        ),
    )
    .unwrap();
    fs::write(root.join("crates/domain/src/lib.rs"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["architecture", "check", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into(),
    )
}

#[test]
fn q07_domain_rejects_transport_storage_and_environment_access() {
    for dependency in [
        "sqlx = '0.9'",
        "renamed = { package = 'sqlx', version = '0.9' }",
        "reqwest = '0.13'",
        "openmis-server = {path = '../server'}",
    ] {
        let (passed, diagnostic) = check(dependency, "pub struct Policy;");
        assert!(!passed);
        assert!(diagnostic.contains("domain"), "{diagnostic}");
    }
    let (passed, diagnostic) = check("", "pub fn hidden() { let _ = std::env::var(\"HIDDEN\"); }");
    assert!(!passed);
    assert!(diagnostic.contains("domain"), "{diagnostic}");
    let (passed, diagnostic) = check(
        "",
        "use std::{env as hidden}; pub fn value() { let _ = hidden::var(\"HIDDEN\"); }",
    );
    assert!(!passed);
    assert!(diagnostic.contains("domain"), "{diagnostic}");
}

#[test]
fn q08_unreviewed_machine_path_fails() {
    let (passed, diagnostic) = check("", "pub const ROOT: &str = \"/home/developer/native\";");
    assert!(!passed);
    assert!(diagnostic.contains("unreviewed"), "{diagnostic}");
}

#[test]
fn q07_pure_domain_is_accepted() {
    let (passed, diagnostic) = check("", "pub fn valid(value: i32) -> bool { value > 0 }");
    assert!(passed, "{diagnostic}");
}
