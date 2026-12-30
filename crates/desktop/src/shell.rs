//! Packaged resources and explicit platform directories are owned by this edge.
use crate::{
    Error,
    bridge::BridgeRequest,
    credentials::OsSecretStore,
    profiles::{Directories, Preferences, Profile, ProfileStore},
    transport::{BridgeResponse, NativeClient},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::Manager;
mod transfers;

pub struct Shell {
    profiles: Mutex<ProfileStore>,
    client: Mutex<Option<Arc<NativeClient<OsSecretStore>>>>,
    credential_state: PathBuf,
    dialog: tokio::sync::Mutex<()>,
}
impl Shell {
    fn client(&self) -> Result<Arc<NativeClient<OsSecretStore>>, Error> {
        // Keep profile selection and client creation under the same lock order.
        let profiles = self.profiles.lock().map_err(|_| Error::Configuration)?;
        let snapshot = profiles.snapshot();
        let mut current = self.client.lock().map_err(|_| Error::Configuration)?;
        if let Some(client) = current.as_ref() {
            return Ok(client.clone());
        }
        let profile = snapshot
            .profiles
            .into_iter()
            .find(|p| Some(p.id()) == snapshot.selected.as_deref())
            .ok_or(Error::Configuration)?;
        let client = Arc::new(NativeClient::new(
            profile,
            &snapshot.instance_id,
            OsSecretStore::new(self.credential_state.clone())?,
        )?);
        *current = Some(client.clone());
        Ok(client)
    }
    fn retire(&self) -> Result<(), Error> {
        if let Some(client) = self.client.lock().map_err(|_| Error::Configuration)?.take() {
            client.deactivate();
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct Options {
    pub preferences: Option<PathBuf>,
    pub cache: Option<PathBuf>,
}
impl Options {
    pub fn parse(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Self, Error> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let slot = if arg == "--preferences-dir" {
                &mut options.preferences
            } else if arg == "--cache-dir" {
                &mut options.cache
            } else {
                return Err(Error::Configuration);
            };
            if slot.is_some() {
                return Err(Error::Configuration);
            }
            let path = PathBuf::from(args.next().ok_or(Error::Configuration)?);
            if !path.is_absolute() {
                return Err(Error::Configuration);
            }
            *slot = Some(path);
        }
        Ok(options)
    }
}
#[tauri::command]
fn desktop_bootstrap(state: tauri::State<'_, Shell>) -> Result<Preferences, Error> {
    Ok(state
        .profiles
        .lock()
        .map_err(|_| Error::Configuration)?
        .snapshot())
}
#[tauri::command]
fn desktop_save_profile(state: tauri::State<'_, Shell>, profile: Profile) -> Result<(), Error> {
    let mut profiles = state.profiles.lock().map_err(|_| Error::Configuration)?;
    profiles.save(profile)?;
    state.retire()
}
#[tauri::command]
fn desktop_select_profile(state: tauri::State<'_, Shell>, id: String) -> Result<Profile, Error> {
    let mut profiles = state.profiles.lock().map_err(|_| Error::Configuration)?;
    let profile = profiles.select(&id)?;
    state.retire()?;
    Ok(profile)
}
#[tauri::command]
async fn desktop_request(
    state: tauri::State<'_, Shell>,
    request: BridgeRequest,
) -> Result<BridgeResponse, Error> {
    state.client()?.request(request).await
}
#[tauri::command]
async fn desktop_sign_in(state: tauri::State<'_, Shell>, provider: String) -> Result<(), Error> {
    state
        .client()?
        .sign_in(provider, |uri| async move {
            tokio::task::spawn_blocking(move || {
                gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
                    .map_err(|_| Error::Configuration)
            })
            .await
            .map_err(|_| Error::Configuration)?
        })
        .await?;
    Ok(())
}
#[tauri::command]
fn desktop_cancel_sign_in(state: tauri::State<'_, Shell>) -> Result<(), Error> {
    state.client()?.cancel_sign_in();
    Ok(())
}
pub fn configure<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
    options: Options,
) -> tauri::Builder<R> {
    builder
        .invoke_handler(tauri::generate_handler![
            desktop_bootstrap,
            desktop_save_profile,
            desktop_select_profile,
            desktop_request,
            desktop_sign_in,
            desktop_cancel_sign_in,
            transfers::desktop_choose_files,
            transfers::desktop_choose_destination,
            transfers::desktop_begin_upload,
            transfers::desktop_upload_progress,
            transfers::desktop_pause_upload,
            transfers::desktop_forget_upload,
            transfers::desktop_download_step,
            transfers::desktop_pause_download,
            transfers::desktop_finish_download,
            transfers::desktop_discard_selection,
            transfers::desktop_export_metadata
        ])
        .setup(move |app| {
            let resolver = app.path();
            let preferences = options
                .preferences
                .clone()
                .map(Ok)
                .unwrap_or_else(|| resolver.app_config_dir())?;
            let cache = options
                .cache
                .clone()
                .map(Ok)
                .unwrap_or_else(|| resolver.app_cache_dir())?;
            let directories = Directories::new(preferences, cache)?;
            app.manage(Shell {
                profiles: Mutex::new(ProfileStore::open(&directories)?),
                client: Mutex::new(None),
                credential_state: directories.preferences().join("session-revocations"),
                dialog: tokio::sync::Mutex::new(()),
            });
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("OpenMIS")
            .data_directory(directories.cache().join("webview"))
            .inner_size(1200.0, 800.0)
            .min_inner_size(360.0, 320.0)
            .on_page_load(|window, payload| {
                if payload.event() == tauri::webview::PageLoadEvent::Started
                    && let Some(shell) = window.try_state::<Shell>()
                    && let Ok(client) = shell.client.lock()
                    && let Some(client) = client.as_ref()
                {
                    client.cancel_local_work();
                }
            })
            .on_navigation(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
            .build()?;
            Ok(())
        })
}
pub fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    configure(tauri::Builder::default(), options).run(tauri::generate_context!())?;
    Ok(())
}
