use super::Shell;
use crate::{
    Error,
    transfers::{
        DownloadReceipt, Selection,
        dialogs::{self, Choice},
        jobs::Snapshot,
    },
};
use openmis_ui::transport::transfers::Download;
#[tauri::command]
pub(super) async fn desktop_choose_files<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Shell>,
    directory: bool,
) -> Result<Vec<Selection>, Error> {
    let _guard = state.dialog.try_lock().map_err(|_| Error::Capacity)?;
    let client = state.client()?;
    let paths = dialogs::choose(
        app,
        if directory {
            Choice::Directory
        } else {
            Choice::Files
        },
    )
    .await?;
    client.approve_files(paths, directory).await
}
#[tauri::command]
pub(super) async fn desktop_choose_destination<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Shell>,
    name: String,
) -> Result<Selection, Error> {
    let _guard = state.dialog.try_lock().map_err(|_| Error::Capacity)?;
    let client = state.client()?;
    let mut paths = dialogs::choose(app, Choice::Save(name)).await?;
    if paths.len() != 1 {
        return Err(Error::Forbidden);
    }
    client.approve_destination(paths.remove(0)).await
}
#[tauri::command]
pub(super) async fn desktop_begin_upload(
    state: tauri::State<'_, Shell>,
    transfer: String,
    handles: Vec<String>,
) -> Result<String, Error> {
    state.client()?.begin_upload(transfer, handles)
}
#[tauri::command]
pub(super) fn desktop_upload_progress(
    state: tauri::State<'_, Shell>,
    job: String,
) -> Result<Snapshot, Error> {
    state.client()?.jobs.snapshot(&job)
}
#[tauri::command]
pub(super) fn desktop_pause_upload(
    state: tauri::State<'_, Shell>,
    job: String,
) -> Result<(), Error> {
    state.client()?.jobs.cancel(&job)
}
#[tauri::command]
pub(super) fn desktop_forget_upload(
    state: tauri::State<'_, Shell>,
    job: String,
) -> Result<(), Error> {
    state.client()?.jobs.forget(&job)
}
#[tauri::command]
pub(super) async fn desktop_download_step(
    state: tauri::State<'_, Shell>,
    handle: String,
    source: Download,
    total: String,
    offset: String,
) -> Result<DownloadReceipt, Error> {
    state
        .client()?
        .download_step(handle, source, total, offset)
        .await
}
#[tauri::command]
pub(super) fn desktop_pause_download(
    state: tauri::State<'_, Shell>,
    handle: String,
) -> Result<(), Error> {
    state.client()?.pause_download(&handle)
}
#[tauri::command]
pub(super) async fn desktop_finish_download(
    state: tauri::State<'_, Shell>,
    handle: String,
) -> Result<(), Error> {
    state.client()?.finish_download(handle).await
}
#[tauri::command]
pub(super) fn desktop_discard_selection(
    state: tauri::State<'_, Shell>,
    handle: String,
) -> Result<(), Error> {
    state.client()?.discard_selection(&handle)
}

#[tauri::command]
pub(super) async fn desktop_export_metadata(
    state: tauri::State<'_, Shell>,
    handle: String,
    source: openmis_ui::artifacts::MetadataSource,
    expected_sha256: String,
) -> Result<(), Error> {
    state
        .client()?
        .export_metadata(handle, source, expected_sha256)
        .await
}
