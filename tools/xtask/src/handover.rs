//! Explicit fixture operator orchestration. Public APIs only create requests and
//! collect evidence references; they never accept this local privileged input.
use super::fencing;
use openmis_compatibility::assessment::{InstallationObservation, Profile};
use openmis_coordination::{
    control::ControlStore,
    handover::{DrainPath, Family, HandoverInventory, HandoverRequest},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Request,
    Abort,
    Retire,
    RecoverRetired,
    RetireStorageFixture,
    Verify,
    Activate,
    ActivateCandidateFixture,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    physical: fencing::Config,
    databases: BTreeMap<String, String>,
    drains: Vec<DrainPath>,
    compatibility_report_id: String,
    handover_id: Option<String>,
    action: Action,
    profile: PathBuf,
    observation: PathBuf,
    fixture_preparation: Option<PathBuf>,
}
fn bounded(path: &Path) -> Result<Vec<u8>, String> {
    let m = fs::symlink_metadata(path).map_err(|_| "Assessment input is unavailable")?;
    if !m.is_file() || m.len() > 16_777_216 {
        return Err("Assessment input must be a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| "Cannot open assessment")?
        .take(16_777_217)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read assessment")?;
    if bytes.len() > 16_777_216 {
        return Err("Assessment input grew beyond its bound".into());
    }
    Ok(bytes)
}
pub fn run(selected: &Path, target: Family) -> Result<(), String> {
    if !selected.is_absolute() {
        return Err(
            "--operator-config must be an absolute private fixture configuration path".into(),
        );
    }
    let selected = selected
        .canonicalize()
        .map_err(|_| "Operator configuration is unavailable")?;
    let base = selected
        .parent()
        .ok_or("Operator configuration has no parent")?;
    let mut config: Config = serde_json::from_str(&fencing::private_text(&selected, 1_048_576)?)
        .map_err(|_| "Invalid handover configuration or unexpected fields")?;
    if matches!(
        config.action,
        Action::ActivateCandidateFixture | Action::RetireStorageFixture
    ) {
        let proof = config
            .fixture_preparation
            .as_ref()
            .ok_or("Physical-copy fixture preparation is required")?;
        let proof: serde_json::Value =
            serde_json::from_slice(&bounded(&fencing::path(base, proof)?)?)
                .map_err(|_| "Invalid physical-copy preparation")?;
        if proof["database_copy"] != "physical-basebackup"
            || proof["installation"] != config.physical.installation
        {
            return Err(
                "The candidate fixture action requires this isolated physical-copy installation"
                    .into(),
            );
        }
    }
    let (control, fence, input) = fencing::prepare(&config.physical, base)?;
    for drain in &mut config.drains {
        drain.path = fencing::path(base, &drain.path)?;
    }
    let inventory = HandoverInventory {
        fence,
        databases: config.databases,
        drains: config.drains,
    };
    let profile = Profile::from_json(&bounded(&fencing::path(base, &config.profile)?)?)
        .map_err(|_| "Invalid compatibility profile")?;
    let observation =
        InstallationObservation::from_json(&bounded(&fencing::path(base, &config.observation)?)?)
            .map_err(|_| "Invalid installation observation")?;
    let output = if config.physical.report.is_absolute() {
        config.physical.report.clone()
    } else {
        base.join(&config.physical.report)
    };
    let mut report = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(output)
        .map_err(|_| "Report must be a new writable file; prior evidence is preserved")?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start operator runtime")?;
    let mut record = None;
    let mut recovery_epoch = None;
    let result: Result<(), String> = runtime.block_on(async {
        let store = ControlStore::connect(control)
            .await
            .map_err(|e| e.to_string())?;
        let mut current = store
            .installation()
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Installation is not registered")?;
        if current.id == config.physical.installation
            && current.epoch == 0
            && config.physical.epoch == 1
            && config.handover_id.is_none()
        {
            store
                .enroll_legacy_generation(&inventory, &input)
                .await
                .map_err(|e| e.to_string())?;
            current = store
                .installation()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("Installation identity disappeared")?;
        }
        if current.id != config.physical.installation || current.epoch != config.physical.epoch {
            return Err("Operator installation or epoch does not match the control store".into());
        }
        let handover = if let Some(id) = &config.handover_id {
            store
                .handover(id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("Handover does not exist")?
        } else {
            store
                .request_handover(HandoverRequest {
                    target_family: target,
                    expected_epoch: current.epoch,
                    compatibility_report_id: config.compatibility_report_id.clone(),
                })
                .await
                .map_err(|e| e.to_string())?
        };
        if handover.target_family != target
            || handover.compatibility_report_id != config.compatibility_report_id
        {
            return Err("Requested transfer differs from the durable handover".into());
        }
        record = Some(handover.clone());
        if matches!(config.action, Action::Request) {
            return Ok(());
        }
        if matches!(config.action, Action::Abort) {
            record = Some(
                store
                    .abort_handover(
                        &handover.id,
                        handover.revision,
                        "Explicit interrupted fixture transfer",
                    )
                    .await
                    .map_err(|e| e.to_string())?,
            );
            return Ok(());
        }
        let mut controller = store
            .handover_controller(&handover.id, handover.revision, inventory)
            .await
            .map_err(|e| e.to_string())?;
        let transition = match config.action {
            Action::Request | Action::Abort => unreachable!(),
            Action::Retire => controller.retire(&input).await,
            Action::RecoverRetired => controller.recover_retired(&input).await.map(|epoch| {
                recovery_epoch = Some(epoch);
            }),
            Action::RetireStorageFixture => controller.retire_storage_fixture(&input).await,
            Action::Verify => controller.verify_settled(&input).await,
            Action::Activate => controller
                .activate(&input, &profile, &observation)
                .await
                .map(|_| ()),
            Action::ActivateCandidateFixture => controller
                .activate_candidate_fixture(&input, &profile, &observation)
                .await
                .map(|_| ()),
        };
        record = store
            .handover(&handover.id)
            .await
            .map_err(|e| e.to_string())?;
        // A live controller owns a session; store.close would wait for that
        // connection. Drop/release is sufficient on every return path.
        transition.map_err(|e| e.to_string())
    });
    let evidence = json!({"format":"openmis.handover-operator/1","fixture_only":true,"status":if result.is_ok(){"verified_transition"}else{"incomplete"},"handover":record,"recovery_epoch":recovery_epoch,"error":result.as_ref().err()});
    report
        .write_all(
            &serde_json::to_vec_pretty(&evidence).map_err(|_| "Cannot encode handover evidence")?,
        )
        .map_err(|_| "Cannot write handover evidence")?;
    report
        .sync_all()
        .map_err(|_| "Cannot persist handover evidence")?;
    result?;
    println!(
        "Handover state persisted. Consult the report for the active family, epoch and remaining operator steps."
    );
    Ok(())
}
