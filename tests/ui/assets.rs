use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use openmis_coordination::installation::{ActiveFamily, Installation, WriteMode};
use openmis_server::{
    config::HttpSettings,
    http::{
        ServiceState, app,
        assets::{AssetBundle, UiBootstrap},
    },
};
use std::{fs, os::unix::fs::symlink, sync::Arc};
use tower::ServiceExt;
fn state() -> Arc<ServiceState> {
    ServiceState::new(
        Installation {
            id: "asset-fixture".into(),
            release_manifest: serde_json::json!({}),
            active_family: ActiveFamily::Openbis,
            epoch: 0,
            mode: WriteMode::ReadOnly,
            admission_open: false,
        },
        HttpSettings {
            bind: "127.0.0.1:0".parse().unwrap(),
            active_requests: 4,
            file_streams: 2,
            request_timeout_seconds: 5,
            max_request_bytes: 4096,
        },
    )
    .unwrap()
}
#[tokio::test]
async fn packaged_assets_survive_relocation_and_bootstrap_changes_without_a_rebuild() {
    let root = std::env::temp_dir().join(format!("openmis-ui-assets-{} ü", std::process::id()));
    fs::create_dir(&root).unwrap();
    for (name, data) in [
        (
            "index.html",
            b"<!doctype html><title>OpenMIS</title>".as_slice(),
        ),
        ("app.js", b"export const app = true;"),
        ("openmis_ui.js", b"export default async function init() {}"),
        ("openmis_ui_bg.wasm", b"\0asm\x01\0\0\0"),
        ("style.css", b"body { color: #123; }"),
    ] {
        fs::write(root.join(name), data).unwrap();
    }
    let assets = AssetBundle::load(&root).unwrap();
    // Loaded package contents must not depend on either the checkout or later cwd.
    fs::rename(&root, root.with_extension("moved")).unwrap();
    for endpoint in ["/first/api/v1/", "/second/api/v1/"] {
        let mut state = state();
        ServiceState::attach_assets(
            &mut state,
            assets.clone(),
            UiBootstrap::new(endpoint.into(), "/login/callback".into(), false).unwrap(),
        )
        .unwrap();
        let application = app(state);
        for path in [
            "/",
            "/login",
            "/login/callback",
            "/operations",
            "/operations/opaque-id",
            "/schemata",
            "/schemata/opaque-release",
            "/models",
            "/models/model-one",
            "/model-applications",
            "/model-previews/new",
            "/model-previews/preview-one",
            "/schema-proposals",
            "/schema-proposals/new",
            "/schema-proposals/proposal-one",
            "/schema-proposals/proposal-one/revisions/audit-one",
            "/workspace",
            "/access",
            "/records",
            "/transfers",
            "/transfers/new",
            "/transfers/transfer%2F%C3%BC",
            "/records/objects/create",
            "/records/objects/id/record%2F%C3%BC",
            "/records/objects/id/record%2F%C3%BC/edit",
            "/processes",
            "/processes/new",
            "/processes/opaque-process",
            "/processes/opaque-process/revisions/opaque-revision",
        ] {
            let response = application
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                response.headers()["content-security-policy"]
                    .to_str()
                    .unwrap()
                    .contains("frame-ancestors 'none'")
            );
            assert_eq!(
                to_bytes(response.into_body(), 1024).await.unwrap(),
                "<!doctype html><title>OpenMIS</title>"
            );
        }
        let response = application
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/ui-bootstrap.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(value["api_base"], endpoint);
        for path in [
            "/assets/../../private",
            "/assets/%2e%2e/private",
            "/assets/unknown",
            "/api/v1/missing",
        ] {
            assert_eq!(
                application
                    .clone()
                    .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status(),
                StatusCode::NOT_FOUND
            );
        }
        let response = application
            .oneshot(
                Request::builder()
                    .uri("/assets/openmis_ui_bg.wasm")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["content-type"], "application/wasm");
    }
    let moved = root.with_extension("moved");
    fs::remove_file(moved.join("app.js")).unwrap();
    symlink("openmis_ui.js", moved.join("app.js")).unwrap();
    assert!(AssetBundle::load(&moved).is_err());
    fs::remove_dir_all(moved).unwrap();
}
