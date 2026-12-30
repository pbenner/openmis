//! GTK's native chooser is invoked on the application thread, with no path IPC.
use crate::Error;
use gtk::prelude::*;
use std::path::PathBuf;
use tauri::Manager;
pub enum Choice {
    Files,
    Directory,
    Save(String),
}
pub async fn choose<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    choice: Choice,
) -> Result<Vec<PathBuf>, Error> {
    if let Choice::Save(name) = &choice
        && (name.is_empty()
            || name.len() > 1024
            || name.contains(['/', '\\'])
            || matches!(name.as_str(), "." | "..")
            || name.chars().any(char::is_control))
    {
        return Err(Error::Forbidden);
    }
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        gtk::glib::MainContext::default().spawn_local(async move {
            let result = async {
                let window = handle
                    .get_webview_window("main")
                    .ok_or(Error::Configuration)?;
                let parent = window.gtk_window().map_err(|_| Error::Configuration)?;
                let (title, action) = match &choice {
                    Choice::Files => ("Select files", gtk::FileChooserAction::Open),
                    Choice::Directory => ("Select directory", gtk::FileChooserAction::SelectFolder),
                    Choice::Save(_) => ("Save verified download", gtk::FileChooserAction::Save),
                };
                let dialog = gtk::FileChooserNative::new(
                    Some(title),
                    Some(&parent),
                    action,
                    Some("Select"),
                    Some("Cancel"),
                );
                dialog.set_modal(true);
                dialog.set_local_only(true);
                dialog.set_select_multiple(matches!(choice, Choice::Files));
                if let Choice::Save(name) = choice {
                    dialog.set_current_name(&name);
                    dialog.set_do_overwrite_confirmation(true);
                }
                let response = dialog.run_future().await;
                let paths = dialog.filenames();
                dialog.destroy();
                if response != gtk::ResponseType::Accept {
                    return Err(Error::Cancelled);
                }
                if paths.is_empty()
                    || paths.len() > 10_000
                    || paths.iter().any(|p| !p.is_absolute())
                {
                    return Err(Error::Capacity);
                }
                Ok(paths)
            }
            .await;
            let _ = sender.send(result);
        });
    })
    .map_err(|_| Error::Configuration)?;
    receiver.await.map_err(|_| Error::Cancelled)?
}
