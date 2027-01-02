use openmis_desktop::shell::{Options, configure};
use tauri::{
    Manager,
    ipc::{CallbackFn, InvokeBody},
    test::{INVOKE_KEY, get_ipc_response, mock_builder},
    webview::InvokeRequest,
};

fn desktop_context() -> tauri::Context<tauri::test::MockRuntime> {
    tauri::generate_context!()
}

#[test]
fn desktop_embeds_the_shared_ui_and_its_wasm_module() {
    let context = desktop_context();
    let assets = context.assets();
    for path in [
        "index.html",
        "assets/app.js",
        "assets/style.css",
        "assets/openmis_ui.js",
    ] {
        assert!(
            assets
                .get(&path.into())
                .is_some_and(|data| !data.is_empty()),
            "missing or empty embedded asset {path}"
        );
    }
    let wasm = assets
        .get(&"assets/openmis_ui_bg.wasm".into())
        .expect("embedded UI module");
    assert!(wasm.starts_with(b"\0asm"));
}

#[test]
fn actual_tauri_acl_denies_remote_frames_other_windows_and_arbitrary_commands() {
    let root = tempfile::tempdir().unwrap();
    let options = Options {
        preferences: Some(root.path().join("preferences")),
        cache: Some(root.path().join("cache")),
    };
    let mut app = configure(mock_builder(), options)
        .build(desktop_context())
        .unwrap();
    // The pinned mock runtime requires one event iteration to execute setup.
    #[allow(deprecated)]
    app.run_iteration(|_, _| {});
    let main = app.get_webview_window("main").unwrap();
    let other = tauri::WebviewWindowBuilder::new(&app, "other", Default::default())
        .data_directory(root.path().join("other-webview"))
        .build()
        .unwrap();
    let call =
        |webview: &tauri::WebviewWindow<tauri::test::MockRuntime>, command: &str, origin: &str| {
            get_ipc_response(
                webview,
                InvokeRequest {
                    cmd: command.into(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: origin.parse().unwrap(),
                    body: InvokeBody::Json(serde_json::json!({})),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
        };
    assert!(call(&main, "desktop_bootstrap", "tauri://localhost").is_ok());
    assert!(call(&main, "desktop_bootstrap", "https://research.example").is_err());
    assert!(call(&other, "desktop_bootstrap", "tauri://localhost").is_err());
    for command in [
        "plugin:shell|execute",
        "plugin:fs|read_file",
        "plugin:opener|open_path",
        "plugin:http|fetch",
        "read_range",
        "approve_upload",
        "authorization",
    ] {
        assert!(
            call(&main, command, "tauri://localhost").is_err(),
            "allowed {command}"
        );
    }
}

#[test]
fn cli_overrides_reject_relative_duplicate_or_unknown_arguments() {
    for args in [
        vec!["--preferences-dir", "relative"],
        vec!["--cache-dir"],
        vec!["--shell", "ls"],
        vec!["--cache-dir", "/one", "--cache-dir", "/two"],
    ] {
        assert!(Options::parse(args.into_iter().map(Into::into)).is_err());
    }
    let root = tempfile::tempdir().unwrap();
    let args = vec![
        "--preferences-dir".into(),
        root.path().join("preferences ü").into_os_string(),
        "--cache-dir".into(),
        root.path().join("cache ü").into_os_string(),
    ];
    let options = Options::parse(args).unwrap();
    assert_eq!(
        options.preferences.unwrap(),
        root.path().join("preferences ü")
    );
}
