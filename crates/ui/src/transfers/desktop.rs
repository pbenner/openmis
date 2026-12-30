//! Native IPC carries opaque selections and bounded status only, never file bytes.
use super::{
    browser::Selection,
    number, relative_path,
    staging::{Failure, Progress},
};
use crate::{desktop::invoke, transport::UiError};
use openmis_contracts::dto;
use serde::Deserialize;
use std::collections::BTreeSet;
#[derive(Deserialize)]
pub struct Selected {
    pub handle: String,
    pub name: String,
    pub size_bytes: String,
}
pub async fn choose(directory: bool) -> Result<Vec<Selection>, Failure> {
    let files: Vec<Selected> = invoke(
        "desktop_choose_files",
        &serde_json::json!({"directory":directory}),
    )
    .await?;
    if files.is_empty() || files.len() > 10_000 {
        return Err(UiError::Protocol.into());
    }
    let mut names = BTreeSet::new();
    let mut total = 0_u64;
    files
        .into_iter()
        .map(|f| {
            let size = number(&f.size_bytes).map_err(Failure::Input)?;
            total = total
                .checked_add(size)
                .filter(|n| *n <= super::manifest::MAX_SAFE_BYTES)
                .ok_or(Failure::Input(
                    "The selected byte count exceeds this client's exact range.",
                ))?;
            if !relative_path(&f.name) || !names.insert(f.name.clone()) || f.handle.len() > 128 {
                return Err(UiError::Protocol.into());
            }
            Ok(Selection {
                file: None,
                native_handle: Some(f.handle),
                path: f.name,
                size,
            })
        })
        .collect()
}
#[derive(Deserialize)]
struct Snapshot {
    state: String,
    phase: String,
    path: String,
    done: String,
    total: String,
    result: Option<dto::FinalizeTransferRequest>,
    error: Option<String>,
    unauthenticated: bool,
}
pub async fn upload(
    transfer: &dto::Transfer,
    selected: &[Selection],
    active: impl Fn() -> bool,
    progress: impl Fn(Progress),
) -> Result<dto::FinalizeTransferRequest, Failure> {
    let handles = selected
        .iter()
        .map(|s| {
            s.native_handle.clone().ok_or(Failure::Input(
                "Select files with the native file chooser before staging.",
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let job: String = invoke(
        "desktop_begin_upload",
        &serde_json::json!({"transfer":transfer.id.0,"handles":handles}),
    )
    .await?;
    let mut pausing = false;
    loop {
        if !active() && !pausing {
            invoke::<()>("desktop_pause_upload", &serde_json::json!({"job":job})).await?;
            pausing = true;
        }
        let state: Snapshot =
            invoke("desktop_upload_progress", &serde_json::json!({"job":job})).await?;
        if active() {
            progress(Progress {
                phase: match state.phase.as_str() {
                    "Verifying staged chunks" => "Verifying staged chunks",
                    "Hashing and staging selected files" => "Hashing and staging selected files",
                    _ => "Starting local work",
                },
                path: state.path,
                done: number(&state.done).map_err(Failure::Input)?,
                total: number(&state.total).map_err(Failure::Input)?,
            });
        }
        if state.state != "running" {
            let _ = invoke::<()>("desktop_forget_upload", &serde_json::json!({"job":job})).await;
            return if pausing || !active() || state.state == "cancelled" {
                Err(Failure::Paused)
            } else if state.unauthenticated {
                Err(UiError::SessionExpired.into())
            } else if state.state == "completed" {
                state.result.ok_or(UiError::Protocol.into())
            } else {
                Err(UiError::LocalFile(state.error.unwrap_or_else(|| {
                    "Native staging failed. Refresh the transfer before resuming.".into()
                }))
                .into())
            };
        }
        crate::browser::delay(200).await?;
    }
}
