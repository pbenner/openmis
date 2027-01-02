mod loading;
mod paths;
mod relocation;
mod search;

use openmis_server::config::ConfigInput;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    file: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "openmis-config-{}-{} ü",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        for dir in ["native", "state", "staging", "cache", "scratch"] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        fs::write(root.join("manifest.json"), "{}").unwrap();
        let file = root.join("settings.toml");
        fs::write(
            &file,
            r#"
[installation]
profile_id = "openbis-7.0.0"
manifest = "manifest.json"
[http]
bind = "127.0.0.1:0"
[legacy]
read_url_env = "TEST_LEGACY"
[control]
url_env = "TEST_CONTROL"
database_name = "openmis_control"
[worker]
mutation_url_env = "TEST_WORKER"
[storage]
committed_root = "native"
state_root = "state"
staging_root = "staging"
cache_root = "cache"
temporary_root = "scratch"
"#,
        )
        .unwrap();
        Self { root, file }
    }
    fn input(&self) -> ConfigInput {
        ConfigInput {
            file: Some(self.file.clone()),
            base: None,
            environment: BTreeMap::from([
                (
                    "TEST_LEGACY".into(),
                    "postgresql://reader:secret-value@127.0.0.1/native".into(),
                ),
                (
                    "TEST_CONTROL".into(),
                    "postgresql://control:secret-value@127.0.0.1/openmis_control".into(),
                ),
                (
                    "TEST_WORKER".into(),
                    "postgresql://worker:secret-value@127.0.0.1/native".into(),
                ),
            ]),
            overrides: BTreeMap::new(),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        if self.root.join("app").is_dir() {
            fs::set_permissions(self.root.join("app"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::remove_dir_all(&self.root).unwrap();
    }
}
mod standalone;
