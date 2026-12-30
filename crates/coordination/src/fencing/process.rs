//! Local Podman isolation profile. Retiring a whole private PID namespace closes
//! inherited descriptors as well as terminating its main storage process. Immutable
//! container IDs are removed, so a stale supervisor cannot restart that generation.
use super::FenceError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerKind {
    Mutation,
    Storage,
}
impl WorkerKind {
    fn label(self) -> &'static str {
        match self {
            Self::Mutation => "mutation",
            Self::Storage => "storage",
        }
    }
}
#[derive(Clone)]
pub struct ContainerFenceSettings {
    pub engine: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub container_id: String,
    pub installation: String,
    pub epoch: i64,
    pub kind: WorkerKind,
    /// Exact host roots granted to this storage broker. Mutation workers have none.
    pub writable_roots: Vec<PathBuf>,
    /// Exact read-only regular files, never directories or control sockets.
    pub readonly_files: Vec<PathBuf>,
    pub timeout_seconds: u32,
}
pub struct GenerationProcessProof {
    settings: ContainerFenceSettings,
    pub(super) ids: std::collections::BTreeSet<String>,
}
impl GenerationProcessProof {
    pub(super) async fn verify_retired(
        &self,
        installation: &str,
        epoch: i64,
        ids: &std::collections::BTreeSet<String>,
    ) -> Result<(), FenceError> {
        if self.settings.installation != installation
            || self.settings.epoch != epoch
            || &self.ids != ids
        {
            return Err(FenceError::WrongIdentity);
        }
        if !generation_ids(&self.settings).await?.is_empty() {
            return Err(FenceError::Incomplete);
        }
        Ok(())
    }
}
async fn generation_ids(
    settings: &ContainerFenceSettings,
) -> Result<std::collections::BTreeSet<String>, FenceError> {
    let installation = format!("label=openmis.installation={}", settings.installation);
    let epoch = format!("label=openmis.epoch={}", settings.epoch);
    let (code, output) = run(
        settings,
        &[
            "ps",
            "--all",
            "--no-trunc",
            "--filter",
            &installation,
            "--filter",
            &epoch,
            "--format",
            "{{.ID}}",
        ],
    )
    .await?;
    if code != 0 {
        return Err(FenceError::Unavailable);
    }
    let output = std::str::from_utf8(&output).map_err(|_| FenceError::Unavailable)?;
    let mut ids = std::collections::BTreeSet::new();
    for id in output.lines() {
        if id.len() != 64
            || !id.bytes().all(|c| c.is_ascii_hexdigit())
            || !ids.insert(id.to_owned())
        {
            return Err(FenceError::WrongIdentity);
        }
    }
    Ok(ids)
}
/// Verify that the local runtime has no omitted container for this installation
/// generation, including stopped containers that a supervisor could restart.
pub async fn verify_generation(
    settings: &ContainerFenceSettings,
    expected: &[String],
) -> Result<GenerationProcessProof, FenceError> {
    if settings.engine.is_empty()
        || !PathBuf::from(&settings.engine[0]).is_absolute()
        || settings.installation.is_empty()
        || settings.epoch <= 0
        || !(1..=60).contains(&settings.timeout_seconds)
        || settings
            .engine
            .iter()
            .any(|s| s == "--remote" || s.starts_with("--url") || s.starts_with("--connection"))
        || expected.is_empty()
        || expected.len() > 256
    {
        return Err(FenceError::Invalid);
    }
    let ids = generation_ids(settings).await?;
    let expected: std::collections::BTreeSet<_> = expected.iter().cloned().collect();
    if ids != expected {
        return Err(FenceError::Incomplete);
    }
    Ok(GenerationProcessProof {
        settings: settings.clone(),
        ids,
    })
}
#[derive(Debug)]
pub struct RetiredContainer {
    pub(super) container_id: String,
    pub(super) installation: String,
    pub(super) epoch: i64,
    pub(super) kind: WorkerKind,
    pub(super) writable_roots: Vec<PathBuf>,
}
impl RetiredContainer {
    pub fn container_id(&self) -> &str {
        &self.container_id
    }
    pub fn installation(&self) -> &str {
        &self.installation
    }
    pub fn epoch(&self) -> i64 {
        self.epoch
    }
    pub fn kind(&self) -> WorkerKind {
        self.kind
    }
    pub fn writable_roots(&self) -> &[PathBuf] {
        &self.writable_roots
    }
}
async fn run(
    settings: &ContainerFenceSettings,
    args: &[&str],
) -> Result<(i32, Vec<u8>), FenceError> {
    let mut child = Command::new(&settings.engine[0])
        .args(&settings.engine[1..])
        .args(args)
        .envs(&settings.environment)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| FenceError::Unavailable)?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or(FenceError::Unavailable)?
        .take(4_194_305);
    let mut stderr = child
        .stderr
        .take()
        .ok_or(FenceError::Unavailable)?
        .take(4_194_305);
    tokio::time::timeout(
        Duration::from_secs(u64::from(settings.timeout_seconds)),
        async {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let (a, b) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
            a.map_err(|_| FenceError::Unavailable)?;
            b.map_err(|_| FenceError::Unavailable)?;
            if out.len() > 4_194_304 || err.len() > 4_194_304 {
                return Err(FenceError::Unavailable);
            }
            let status = child.wait().await.map_err(|_| FenceError::Unavailable)?;
            Ok((status.code().ok_or(FenceError::Unavailable)?, out))
        },
    )
    .await
    .map_err(|_| FenceError::Unavailable)?
}
async fn inspect(settings: &ContainerFenceSettings) -> Result<Value, FenceError> {
    let (code, output) = run(settings, &["container", "inspect", &settings.container_id]).await?;
    if code != 0 {
        return Err(FenceError::Unavailable);
    }
    let mut values: Vec<Value> =
        serde_json::from_slice(&output).map_err(|_| FenceError::Unavailable)?;
    if values.len() != 1 {
        return Err(FenceError::WrongIdentity);
    }
    Ok(values.remove(0))
}
fn validate_paths(paths: &mut [PathBuf], directory: bool) -> Result<(), FenceError> {
    for path in paths {
        if !path.is_absolute() {
            return Err(FenceError::Invalid);
        }
        let canonical = path.canonicalize().map_err(|_| FenceError::Unavailable)?;
        if (directory && !canonical.is_dir()) || (!directory && !canonical.is_file()) {
            return Err(FenceError::UnsafeIsolation);
        }
        *path = canonical;
    }
    Ok(())
}
fn profile(settings: &ContainerFenceSettings, value: &Value) -> Result<(), FenceError> {
    let no_caps = |key| match value.get(key) {
        Some(Value::Null) => true,
        Some(Value::Array(values)) => values.is_empty(),
        _ => false,
    };
    let labels = &value["Config"]["Labels"];
    let host = &value["HostConfig"];
    if value["Id"].as_str() != Some(&settings.container_id)
        || labels["openmis.installation"].as_str() != Some(&settings.installation)
        || labels["openmis.epoch"].as_str() != Some(settings.epoch.to_string().as_str())
        || labels["openmis.role"].as_str() != Some(settings.kind.label())
    {
        return Err(FenceError::WrongIdentity);
    }
    if host["Privileged"] != false
        || host["ReadonlyRootfs"] != true
        || host["PidMode"].as_str() != Some("private")
        || host["IpcMode"].as_str() != Some("private")
        || host["NetworkMode"]
            .as_str()
            .is_none_or(|mode| mode == "host" || mode.starts_with("ns:"))
        || host["RestartPolicy"]["Name"].as_str() != Some("no")
        || !host["CapDrop"]
            .as_array()
            .is_some_and(|caps| !caps.is_empty())
        || !no_caps("EffectiveCaps")
        || !no_caps("BoundingCaps")
        || !host["CapAdd"].as_array().is_some_and(Vec::is_empty)
        || !host["SecurityOpt"].as_array().is_some_and(|opts| {
            opts.iter()
                .any(|o| o == "no-new-privileges" || o == "no-new-privileges=true")
        })
        || !host["Devices"].as_array().is_some_and(Vec::is_empty)
    {
        return Err(FenceError::UnsafeIsolation);
    }
    let mounts = value["Mounts"]
        .as_array()
        .ok_or(FenceError::UnsafeIsolation)?;
    let mut writable = Vec::new();
    let mut readonly = Vec::new();
    for mount in mounts {
        if mount["Type"] != "bind" || mount["Propagation"] != "rprivate" {
            return Err(FenceError::UnsafeIsolation);
        }
        let destination = std::path::Path::new(
            mount["Destination"]
                .as_str()
                .ok_or(FenceError::UnsafeIsolation)?,
        );
        if !destination.is_absolute()
            || destination == std::path::Path::new("/")
            || ["/proc", "/sys", "/dev"]
                .iter()
                .any(|root| destination.starts_with(root))
        {
            return Err(FenceError::UnsafeIsolation);
        }
        let source = PathBuf::from(
            mount["Source"]
                .as_str()
                .ok_or(FenceError::UnsafeIsolation)?,
        )
        .canonicalize()
        .map_err(|_| FenceError::Unavailable)?;
        match mount["RW"].as_bool() {
            Some(true) if settings.writable_roots.contains(&source) => writable.push(source),
            Some(false) if settings.readonly_files.contains(&source) => readonly.push(source),
            _ => return Err(FenceError::UnsafeIsolation),
        }
    }
    writable.sort();
    readonly.sort();
    let mut roots = settings.writable_roots.clone();
    let mut files = settings.readonly_files.clone();
    roots.sort();
    files.sort();
    if writable != roots || readonly != files {
        return Err(FenceError::UnsafeIsolation);
    }
    Ok(())
}
/// No shell, host PID namespace, writable mutation-worker mount, restart policy,
/// runtime socket or broad host-directory mount is accepted by this profile.
pub(crate) async fn inspect_isolated(settings: &ContainerFenceSettings) -> Result<(), FenceError> {
    let mut settings = settings.clone();
    validate_settings(&settings)?;
    validate_paths(&mut settings.writable_roots, true)?;
    validate_paths(&mut settings.readonly_files, false)?;
    let current = inspect(&settings).await?;
    profile(&settings, &current)?;
    if current["State"]["Running"] == true {
        let pid = current["State"]["Pid"]
            .as_u64()
            .filter(|pid| *pid > 1)
            .ok_or(FenceError::UnsafeIsolation)?;
        // Linux procfs protocol paths, not deployment or data roots. A private PID
        // namespace's init exit kills descendants, including inherited-FD holders.
        let worker_ns = std::fs::read_link(format!("/proc/{pid}/ns/pid"))
            .map_err(|_| FenceError::Unavailable)?;
        let caller_ns =
            std::fs::read_link("/proc/self/ns/pid").map_err(|_| FenceError::Unavailable)?;
        if worker_ns == caller_ns {
            return Err(FenceError::UnsafeIsolation);
        }
        let worker_net = std::fs::read_link(format!("/proc/{pid}/ns/net"))
            .map_err(|_| FenceError::Unavailable)?;
        let caller_net =
            std::fs::read_link("/proc/self/ns/net").map_err(|_| FenceError::Unavailable)?;
        if worker_net == caller_net {
            return Err(FenceError::UnsafeIsolation);
        }
        let status = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .map_err(|_| FenceError::Unavailable)?;
        for field in ["CapInh:", "CapPrm:", "CapEff:", "CapBnd:", "CapAmb:"] {
            let value = status
                .lines()
                .find_map(|line| line.strip_prefix(field))
                .ok_or(FenceError::UnsafeIsolation)?
                .trim();
            if u64::from_str_radix(value, 16).map_err(|_| FenceError::UnsafeIsolation)? != 0 {
                return Err(FenceError::UnsafeIsolation);
            }
        }
        if status
            .lines()
            .find_map(|line| line.strip_prefix("NoNewPrivs:"))
            .map(str::trim)
            != Some("1")
        {
            return Err(FenceError::UnsafeIsolation);
        }
    }
    Ok(())
}
pub async fn retire_container(
    mut settings: ContainerFenceSettings,
) -> Result<RetiredContainer, FenceError> {
    inspect_isolated(&settings).await?;
    validate_paths(&mut settings.writable_roots, true)?;
    validate_paths(&mut settings.readonly_files, false)?;
    let current = inspect(&settings).await?;
    if current["State"]["Running"] == true {
        let (code, _) = run(
            &settings,
            &["kill", "--signal", "KILL", &settings.container_id],
        )
        .await?;
        if code != 0 {
            return Err(FenceError::Unavailable);
        }
    }
    let (code, _) = run(
        &settings,
        &["wait", "--condition", "stopped", &settings.container_id],
    )
    .await?;
    if code != 0 {
        return Err(FenceError::Unavailable);
    }
    let stopped = inspect(&settings).await?;
    profile(&settings, &stopped)?;
    if stopped["State"]["Running"] != false || stopped["State"]["Pid"] != 0 {
        return Err(FenceError::UnsafeIsolation);
    }
    let (code, _) = run(&settings, &["rm", &settings.container_id]).await?;
    if code != 0 {
        return Err(FenceError::Unavailable);
    }
    let (exists, _) = run(&settings, &["container", "exists", &settings.container_id]).await?;
    if exists != 1 {
        return Err(FenceError::UnsafeIsolation);
    }
    Ok(RetiredContainer {
        container_id: settings.container_id,
        installation: settings.installation,
        epoch: settings.epoch,
        kind: settings.kind,
        writable_roots: settings.writable_roots,
    })
}

// Used only after a durable controller record proves that this exact immutable
// container was inspected under the isolation profile before any retirement.
pub(crate) async fn absent(settings: &ContainerFenceSettings) -> Result<bool, FenceError> {
    validate_settings(settings)?;
    let (code, _) = run(settings, &["container", "exists", &settings.container_id]).await?;
    match code {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FenceError::Unavailable),
    }
}
pub(crate) async fn verify_remaining(
    settings: &ContainerFenceSettings,
    expected: &[String],
) -> Result<(), FenceError> {
    validate_settings(settings)?;
    let actual = generation_ids(settings).await?;
    if actual == expected.iter().cloned().collect() {
        Ok(())
    } else {
        Err(FenceError::Incomplete)
    }
}

/// Stopped or differently labelled containers with overlapping writable mounts
/// could restart outside the selected generation. Inspect the complete runtime.
pub(crate) async fn verify_exclusive_roots(
    workers: &[ContainerFenceSettings],
) -> Result<(), FenceError> {
    let first = workers.first().ok_or(FenceError::Incomplete)?;
    validate_settings(first)?;
    let (code, output) = run(first, &["ps", "--all", "--no-trunc", "--format", "{{.ID}}"]).await?;
    if code != 0 {
        return Err(FenceError::Unavailable);
    }
    let output = std::str::from_utf8(&output).map_err(|_| FenceError::Unavailable)?;
    let ids: Vec<_> = output.lines().collect();
    if ids.len() > 1024 {
        return Err(FenceError::Incomplete);
    }
    let roots: Vec<_> = workers
        .iter()
        .flat_map(|w| w.writable_roots.iter())
        .collect();
    for id in ids {
        if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(FenceError::WrongIdentity);
        }
        if workers.iter().any(|w| w.container_id == id) {
            continue;
        }
        let mut settings = first.clone();
        settings.container_id = id.into();
        let value = match inspect(&settings).await {
            Ok(value) => value,
            Err(FenceError::Unavailable) => {
                // An unrelated installation can retire an immutable container
                // between listing and inspection. Only independently confirmed
                // absence makes that identity harmless; engine/inspection errors
                // with an existing or unobservable container still fail closed.
                if absent(&settings).await? {
                    continue;
                }
                return Err(FenceError::Unavailable);
            }
            Err(error) => return Err(error),
        };
        let mounts = value["Mounts"].as_array().ok_or(FenceError::Unavailable)?;
        for mount in mounts {
            if mount["RW"] != true {
                continue;
            }
            let source = PathBuf::from(
                mount["Source"]
                    .as_str()
                    .ok_or(FenceError::UnsafeIsolation)?,
            );
            let source = source
                .canonicalize()
                .map_err(|_| FenceError::UnsafeIsolation)?;
            if roots
                .iter()
                .any(|root| source.starts_with(root) || root.starts_with(&source))
            {
                return Err(FenceError::UnaccountedRole);
            }
        }
    }
    Ok(())
}
fn validate_settings(settings: &ContainerFenceSettings) -> Result<(), FenceError> {
    if settings.engine.is_empty()
        || !PathBuf::from(&settings.engine[0]).is_absolute()
        || settings.container_id.len() != 64
        || !settings.container_id.bytes().all(|c| c.is_ascii_hexdigit())
        || settings.installation.is_empty()
        || settings.epoch <= 0
        || !(1..=60).contains(&settings.timeout_seconds)
        || settings
            .engine
            .iter()
            .any(|s| s == "--remote" || s.starts_with("--url") || s.starts_with("--connection"))
        || (settings.kind == WorkerKind::Mutation && !settings.writable_roots.is_empty())
        || (settings.kind == WorkerKind::Storage && settings.writable_roots.is_empty())
    {
        return Err(FenceError::Invalid);
    }
    Ok(())
}
