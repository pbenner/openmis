//! File selection and bounded slicing. No complete File is read into WASM memory.
use super::{CHUNK_BYTES, relative_path};
use crate::transport::Client;
use openmis_contracts::dto;
use std::collections::BTreeMap;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

#[derive(Clone)]
pub struct Selection {
    pub file: Option<web_sys::File>,
    pub native_handle: Option<String>,
    pub path: String,
    pub size: u64,
}
pub use super::staging::{Failure, Progress};
pub fn select(files: web_sys::FileList) -> Result<Vec<Selection>, Failure> {
    if files.length() == 0 || files.length() > 10_000 {
        return Err(Failure::Input("Select between 1 and 10,000 files."));
    }
    let mut result = Vec::new();
    let mut paths = BTreeMap::new();
    let mut total = 0_u64;
    for i in 0..files.length() {
        let file = files
            .get(i)
            .ok_or(Failure::Input("A selected file is unavailable."))?;
        let path = js_sys::Reflect::get(&file, &"webkitRelativePath".into())
            .ok()
            .and_then(|p| p.as_string())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| file.name());
        let size = file.size();
        if !size.is_finite()
            || size < 0.0
            || size.fract() != 0.0
            || size > super::manifest::MAX_SAFE_BYTES as f64
            || !relative_path(&path)
            || paths.insert(path.clone(), ()).is_some()
        {
            return Err(Failure::Input(
                "Select distinct files with valid relative paths and exactly representable sizes.",
            ));
        }
        total = total
            .checked_add(size as u64)
            .filter(|n| *n <= super::manifest::MAX_SAFE_BYTES)
            .ok_or(Failure::Input(
                "The selected byte count exceeds this browser's exact range.",
            ))?;
        result.push(Selection {
            file: Some(file),
            native_handle: None,
            path,
            size: size as u64,
        });
    }
    for path in paths.keys() {
        let mut prefix = path.as_str();
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            if paths.contains_key(parent) {
                return Err(Failure::Input(
                    "A selected file conflicts with a directory path.",
                ));
            }
            prefix = parent;
        }
    }
    Ok(result)
}
pub fn inputs(files: &[Selection]) -> Vec<dto::TransferFileInput> {
    files
        .iter()
        .enumerate()
        .map(|(i, f)| dto::TransferFileInput {
            file_key: format!("file-{i}"),
            logical_path: f.path.clone(),
            size_bytes: dto::UnsignedString(f.size.to_string()),
        })
        .collect()
}
async fn slice(file: &Selection, offset: u64, length: u64) -> Result<Vec<u8>, Failure> {
    if length > CHUNK_BYTES || offset.checked_add(length).is_none_or(|end| end > file.size) {
        return Err(Failure::Input("Invalid local file range."));
    }
    let blob = file
        .file
        .as_ref()
        .ok_or(Failure::Input("The browser file selection is unavailable."))?
        .slice_with_f64_and_f64(offset as f64, (offset + length) as f64)
        .map_err(|_| Failure::Input("The selected file cannot be read. Select it again."))?;
    let buffer = JsFuture::from(blob.array_buffer())
        .await
        .map_err(|_| Failure::Input("The selected file cannot be read. Select it again."))?;
    let array = js_sys::Uint8Array::new(&buffer);
    if u64::from(array.length()) != length {
        return Err(Failure::Input(
            "The selected file changed or could not be read completely.",
        ));
    }
    Ok(array.to_vec())
}
struct BrowserIo<'a, A, P> {
    client: &'a Client,
    selected: &'a [Selection],
    active: A,
    progress: P,
}
impl<A: Fn() -> bool, P: Fn(Progress)> super::staging::Io for BrowserIo<'_, A, P> {
    fn list_chunks(
        &self,
        id: String,
        cursor: Option<String>,
    ) -> super::staging::Task<'_, Result<dto::TransferChunkPage, Failure>> {
        Box::pin(async move {
            Ok(self
                .client
                .list_transfer_chunks(&id, cursor.as_deref())
                .await?)
        })
    }
    fn read_range(
        &self,
        id: String,
        offset: u64,
        length: u64,
    ) -> super::staging::Task<'_, Result<Vec<u8>, Failure>> {
        Box::pin(async move {
            let file = self
                .selected
                .iter()
                .find(|f| f.path == id)
                .ok_or(Failure::Input("The selected file is unavailable."))?;
            slice(file, offset, length).await
        })
    }
    fn put_chunk(
        &self,
        id: String,
        index: u64,
        sha256: String,
        bytes: Vec<u8>,
    ) -> super::staging::Task<'_, Result<(), Failure>> {
        Box::pin(async move {
            Ok(self
                .client
                .put_transfer_chunk(&id, index, &sha256, bytes)
                .await?)
        })
    }
    fn active(&self) -> bool {
        (self.active)()
    }
    fn progress(&self, value: Progress) {
        (self.progress)(value);
    }
}
pub async fn upload(
    client: &Client,
    transfer: &dto::Transfer,
    selected: &[Selection],
    active: impl Fn() -> bool,
    progress: impl Fn(Progress),
) -> Result<dto::FinalizeTransferRequest, Failure> {
    if crate::desktop::available() {
        return super::desktop::upload(transfer, selected, active, progress).await;
    }
    let files = selected
        .iter()
        .map(|f| super::staging::LocalFile {
            id: f.path.clone(),
            path: f.path.clone(),
            size: f.size,
        })
        .collect::<Vec<_>>();
    super::staging::upload(
        &BrowserIo {
            client,
            selected,
            active,
            progress,
        },
        transfer,
        &files,
    )
    .await
}
pub fn event_files(event: &web_sys::Event) -> Result<Vec<Selection>, Failure> {
    let input = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        .and_then(|i| i.files())
        .ok_or(Failure::Input("Select local files to continue."))?;
    select(input)
}
