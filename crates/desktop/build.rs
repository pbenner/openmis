//! Embed packaged UI and restrict every application command through Tauri ACLs.
fn main() {
    let contract = "../../specs/001-openmis-foundation/contracts/openapi.json";
    println!("cargo:rerun-if-changed={contract}");
    let schema: serde_json::Value =
        serde_json::from_slice(&std::fs::read(contract).expect("Public contract"))
            .expect("Valid public contract");
    let mut routes = String::from("pub const ROUTES: &[(&str, &str, &str)] = &[\n");
    for (path, methods) in schema["paths"].as_object().expect("Public paths") {
        for (method, operation) in methods.as_object().expect("Path operations") {
            if let Some(id) = operation.get("operationId").and_then(|v| v.as_str()) {
                routes.push_str(&format!(
                    "({:?}, {:?}, {:?}),\n",
                    method.to_uppercase(),
                    path,
                    id
                ));
            }
        }
    }
    routes.push_str("];\n");
    let output =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(output.join("routes.rs"), routes).expect("Contract operation inventory");
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "desktop_bootstrap",
            "desktop_save_profile",
            "desktop_select_profile",
            "desktop_request",
            "desktop_sign_in",
            "desktop_cancel_sign_in",
            "desktop_choose_files",
            "desktop_choose_destination",
            "desktop_begin_upload",
            "desktop_upload_progress",
            "desktop_pause_upload",
            "desktop_forget_upload",
            "desktop_download_step",
            "desktop_pause_download",
            "desktop_finish_download",
            "desktop_discard_selection",
            "desktop_export_metadata",
        ]),
    ))
    .expect("Desktop assets and capability configuration must be valid");
}
