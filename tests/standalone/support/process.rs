use super::postgres::Cluster;
use std::{
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub struct Site {
    pub dir: PathBuf,
    pub config: PathBuf,
    pub origin: String,
    binary: PathBuf,
}
impl Site {
    pub fn new(db: &Cluster, label: &str) -> Self {
        let dir = db.root.join(format!("site ü {label}"));
        let app = dir.join("installed");
        fs::create_dir_all(&app).unwrap();
        let binary = app.join("server");
        fs::copy(env!("CARGO_BIN_EXE_openmis-server"), &binary).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o500)).unwrap();
        fs::set_permissions(&app, fs::Permissions::from_mode(0o500)).unwrap();
        let config = dir.join("site.toml");
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let mut example = include_str!("../../../dev/openmis.standalone.toml")
            .replace("127.0.0.1:8080", &addr.to_string())
            .replace("local/standalone/", "");
        if std::env::var_os("OPENMIS_TEST_ABSOLUTE_ROOTS").is_some() {
            for root in ["state", "cache", "tmp", "stage"] {
                example = example.replace(
                    &format!("= \"{root}\""),
                    &format!("= \"{}\"", dir.join(root).display()),
                );
            }
        }
        fs::write(&config, example).unwrap();
        Self {
            config,
            binary,
            dir,
            origin: format!("http://{addr}"),
        }
    }
    pub fn command(&self, db: &Cluster, action: &str, setup: bool) -> Command {
        let mut cmd = Command::new(&self.binary);
        cmd.env_clear()
            .current_dir(&db.root)
            .args(action.split_whitespace())
            .arg("--config")
            .arg(&self.config)
            .env("OPENMIS_RESEARCH_URL", db.url("om_reader", "om_data"))
            .env(
                "OPENMIS_CONTROL_DATABASE_URL",
                db.url("om_control", "om_control"),
            );
        if setup {
            cmd.env("OPENMIS_SETUP_URL", db.url("om_setup", "postgres"))
                .env(
                    "OPENMIS_CONTROL_OWNER_URL",
                    db.url("om_control_owner", "om_control"),
                )
                .env(
                    "OPENMIS_RESEARCH_OWNER_URL",
                    db.url("om_research_owner", "om_data"),
                );
        }
        cmd
    }
    pub async fn start(&self, cmd: &mut Command) -> Running {
        let mut child = Running::spawn(cmd);
        let deadline = Instant::now() + Duration::from_secs(30);
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(1))
            .build()
            .unwrap();
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                panic!("startup {status}: {}", child.diagnostics());
            }
            if client
                .get(format!("{}/api/v1/health", self.origin))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return child;
            }
            assert!(Instant::now() < deadline, "no health response");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::set_permissions(
            self.binary.parent().unwrap(),
            fs::Permissions::from_mode(0o700),
        );
    }
}
pub struct Running(pub Child);
impl Running {
    pub fn spawn(cmd: &mut Command) -> Self {
        Self(
            cmd.stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }
    pub fn diagnostics(&mut self) -> String {
        use std::io::Read;
        let mut s = String::new();
        self.0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        self.0
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert!(
            !s.contains("test-private") && !s.contains("postgresql://"),
            "credentials leaked"
        );
        s
    }
    pub async fn reject(cmd: &mut Command) -> String {
        let mut child = Self::spawn(cmd);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                let out = child.diagnostics();
                assert!(!status.success(), "unexpected success {out}");
                return out;
            }
            assert!(Instant::now() < deadline, "expected prompt refusal");
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Site {
    pub fn binding(&self) -> serde_json::Value {
        serde_json::from_slice(&fs::read(self.dir.join("state/installation.json")).unwrap())
            .unwrap()
    }
}
