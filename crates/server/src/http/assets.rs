//! Read-only package contents loaded once through an anchored directory handle.
//! Runtime bootstrap is separate from identical, relocatable WASM/JS/CSS assets.
use super::{ServiceState, TraceId, problem};
pub use crate::config::UiBootstrap;
use axum::{
    body::{Body, Bytes},
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use rustix::fs::{Mode, OFlags, ResolveFlags, open, openat2};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path as FilePath, sync::Arc};
const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'";
const FILES: [(&str, &str); 5] = [
    ("index.html", "text/html; charset=utf-8"),
    ("app.js", "text/javascript; charset=utf-8"),
    ("openmis_ui.js", "text/javascript; charset=utf-8"),
    ("openmis_ui_bg.wasm", "application/wasm"),
    ("style.css", "text/css; charset=utf-8"),
];
struct Asset {
    bytes: Bytes,
    mime: &'static str,
    etag: String,
}
#[derive(Clone)]
pub struct AssetBundle {
    files: Arc<BTreeMap<&'static str, Asset>>,
}
impl AssetBundle {
    pub fn load(root: &FilePath) -> Result<Self, &'static str> {
        if !root.is_absolute() {
            return Err("asset_root_must_be_absolute");
        }
        let directory = open(
            root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| "asset_root_unavailable")?;
        let mut files = BTreeMap::new();
        let mut total = 0;
        for (name, mime) in FILES {
            let fd = openat2(
                &directory,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
            )
            .map_err(|_| "asset_file_unavailable")?;
            let file = File::from(fd);
            let metadata = file.metadata().map_err(|_| "asset_file_unavailable")?;
            if !metadata.is_file() || metadata.len() > 64 * 1024 * 1024 {
                return Err("invalid_asset_file");
            }
            let mut bytes = Vec::new();
            file.take(64 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "asset_read_failed")?;
            if bytes.len() > 64 * 1024 * 1024 {
                return Err("invalid_asset_file");
            }
            total += bytes.len();
            if total > 80 * 1024 * 1024 {
                return Err("asset_bundle_too_large");
            }
            if name.ends_with(".wasm") && !bytes.starts_with(b"\0asm\x01\0\0\0") {
                return Err("invalid_wasm_asset");
            }
            if !name.ends_with(".wasm") && std::str::from_utf8(&bytes).is_err() {
                return Err("invalid_text_asset");
            }
            let etag = format!("\"{:x}\"", Sha256::digest(&bytes));
            files.insert(
                name,
                Asset {
                    bytes: Bytes::from(bytes),
                    mime,
                    etag,
                },
            );
        }
        Ok(Self {
            files: Arc::new(files),
        })
    }
}
fn secured(mut response: Response) -> Response {
    for (name, value) in [
        ("content-security-policy", POLICY),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
        ("x-frame-options", "DENY"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}
pub(super) fn index(state: &ServiceState, request: &Request) -> Response {
    serve(state, request, "index.html")
}
fn serve(state: &ServiceState, request: &Request, name: &str) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace");
    let Some(bundle) = state.assets.as_ref() else {
        return problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "ui_unavailable",
            "The OpenMIS interface is unavailable.",
            trace,
            true,
        );
    };
    let Some(asset) = bundle.files.get(name) else {
        return problem(
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested resource is unavailable.",
            trace,
            false,
        );
    };
    if name != "index.html"
        && request
            .headers()
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            == Some(asset.etag.as_str())
    {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        response.headers_mut().insert(
            header::ETAG,
            HeaderValue::from_str(&asset.etag).expect("digest ETag"),
        );
        return secured(response);
    }
    let mut response = Body::from(asset.bytes.clone()).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(asset.mime));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if name == "index.html" {
            "no-store"
        } else {
            "no-cache"
        }),
    );
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&asset.etag).expect("digest ETag"),
    );
    secured(response)
}
pub(super) async fn shell(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    index(&state, &request)
}
pub(super) async fn file(
    State(state): State<Arc<ServiceState>>,
    path: Result<Path<String>, axum::extract::rejection::PathRejection>,
    request: Request,
) -> Response {
    let name = match path {
        Ok(Path(name)) if name != "index.html" => name,
        _ => String::new(),
    };
    serve(&state, &request, &name)
}
pub(super) async fn bootstrap(State(state): State<Arc<ServiceState>>) -> Response {
    secured(
        (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            serde_json::to_string(&state.ui_bootstrap).expect("typed bootstrap"),
        )
            .into_response(),
    )
}
