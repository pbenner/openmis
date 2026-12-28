use openmis_coordination::fencing::{ContainerFenceSettings, WorkerKind};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::{Command, Output},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn engine(command: &[String], environment: &BTreeMap<String, String>, args: &[&str]) -> Output {
    Command::new(&command[0])
        .args(&command[1..])
        .args(args)
        .envs(environment)
        .output()
        .unwrap()
}

pub struct StorageFixture {
    pub command: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub id: String,
    pub installation: String,
    pub epoch: i64,
    pub output: PathBuf,
    pub probe: PathBuf,
}
impl StorageFixture {
    pub async fn launch() -> Self {
        Self::launch_generation(None, 1).await
    }
    pub async fn launch_generation(installation_id: Option<&str>, epoch: i64) -> Self {
        let config = PathBuf::from(
            std::env::var("OPENMIS_FIXTURE_CONFIG")
                .expect("Explicit fixture configuration required"),
        );
        let probe = PathBuf::from(
            std::env::var("OPENMIS_FENCING_PROBE")
                .expect("Explicit built descriptor probe required"),
        );
        let output = PathBuf::from(
            std::env::var("OPENMIS_FENCING_OUTPUT_DIR")
                .expect("Explicit fresh fencing output root required"),
        );
        assert!(config.is_absolute() && probe.is_absolute() && output.is_absolute());
        assert!(probe.is_file());
        let config_value: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
        let command: Vec<String> =
            serde_json::from_value(config_value["container_command"].clone()).unwrap();
        let environment: BTreeMap<String, String> =
            serde_json::from_value(config_value["container_env"].clone()).unwrap();
        let mut runtime = PathBuf::from(config_value["runtime_manifest"].as_str().unwrap());
        if !runtime.is_absolute() {
            runtime = config.parent().unwrap().join(runtime);
        }
        let runtime: Value = serde_json::from_slice(&fs::read(runtime).unwrap()).unwrap();
        fs::create_dir_all(&output).unwrap();
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let output = output.join(unique.to_string());
        fs::create_dir(&output).unwrap();
        let name = format!("openmis-fence-probe-{unique}");
        let installation = installation_id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("storage-fixture-{unique}"));
        let epoch_label = format!("openmis.epoch={epoch}");
        let volume = format!("{}:/storage", output.display());
        let executable = format!("{}:/fencing-probe:ro", probe.display());
        let label = format!("openmis.installation={installation}");
        let mut args = vec![
            "run",
            "--detach",
            "--name",
            &name,
            "--cgroups",
            "disabled",
            "--network",
            "none",
            "--ipc",
            "private",
            "--read-only",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--restart",
            "no",
            "--label",
            &label,
            "--label",
            &epoch_label,
            "--label",
            "openmis.role=storage",
            "--volume",
            &volume,
            "--volume",
            &executable,
        ];
        let image = runtime["java"]["image"].as_str().unwrap();
        if config_value["namespace_mode"] == "single-id-namespace" {
            args.extend([
                "--user",
                "0:0",
                "--entrypoint",
                "/fencing-probe",
                image,
                "/storage",
            ]);
        } else {
            args.extend([
                "--userns",
                "keep-id:uid=65534,gid=65534",
                "--user",
                "65534:65534",
                "--entrypoint",
                "/fencing-probe",
                image,
                "/storage",
            ]);
        }
        let launched = engine(&command, &environment, &args);
        assert!(
            launched.status.success(),
            "Cannot launch isolated fencing probe: {}",
            String::from_utf8_lossy(&launched.stderr)
        );
        let id = String::from_utf8(launched.stdout)
            .unwrap()
            .trim()
            .to_owned();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !output.join("ready").is_file() {
            assert!(
                Instant::now() < deadline,
                "Descriptor-holder probe did not become ready; inspect {name}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(fs::read(output.join("held-file")).unwrap(), b"original");
        Self {
            command,
            environment,
            id,
            installation,
            epoch,
            output,
            probe,
        }
    }
    pub fn settings(&self) -> ContainerFenceSettings {
        ContainerFenceSettings {
            engine: self.command.clone(),
            environment: self.environment.clone(),
            container_id: self.id.clone(),
            installation: self.installation.clone(),
            epoch: self.epoch,
            kind: WorkerKind::Storage,
            writable_roots: vec![self.output.clone()],
            readonly_files: vec![self.probe.clone()],
            timeout_seconds: 15,
        }
    }
    pub fn engine(&self, args: &[&str]) -> Output {
        engine(&self.command, &self.environment, args)
    }
}
