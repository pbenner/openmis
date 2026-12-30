//! Bounded ranged downloads into a user-selected writable file handle.
use crate::{
    browser,
    transport::{Client, UiError, transfers::Download},
};
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use sha2::{Digest, Sha256};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

fn method(value: &JsValue, name: &str) -> Result<Function, UiError> {
    Reflect::get(value, &name.into())
        .map_err(|_| UiError::Configuration)?
        .dyn_into()
        .map_err(|_| UiError::Configuration)
}
async fn promise(value: JsValue) -> Result<JsValue, UiError> {
    JsFuture::from(value.dyn_into::<Promise>().map_err(|_| UiError::Protocol)?)
        .await
        .map_err(|_| UiError::Network)
}
pub fn supported() -> bool {
    crate::desktop::available()
        || browser::window().is_ok_and(|w| method(&w, "showSaveFilePicker").is_ok())
}
/// Invoke directly from a click handler, before yielding user activation.
pub fn choose(name: &str) -> Result<JsValue, UiError> {
    if crate::desktop::available() {
        let name = name.to_owned();
        return Ok(wasm_bindgen_futures::future_to_promise(async move {
            let selected: super::desktop::Selected = crate::desktop::invoke(
                "desktop_choose_destination",
                &serde_json::json!({"name":name}),
            )
            .await
            .map_err(|_| JsValue::from_str("No destination selected"))?;
            Ok(JsValue::from_str(&selected.handle))
        })
        .into());
    }
    let window = browser::window()?;
    let options = Object::new();
    Reflect::set(&options, &"suggestedName".into(), &name.into())
        .map_err(|_| UiError::Configuration)?;
    method(&window, "showSaveFilePicker")?
        .call1(&window, &options)
        .map_err(|_| UiError::Configuration)
}
#[derive(Clone)]
pub struct Sink {
    writer: JsValue,
    native: Option<String>,
    pub offset: u64,
    pub digest: Option<String>,
    hash: Sha256,
}
impl Sink {
    pub async fn open(choice: JsValue) -> Result<Self, UiError> {
        let handle = promise(choice).await?;
        if crate::desktop::available() {
            return Ok(Self {
                writer: JsValue::NULL,
                native: Some(handle.as_string().ok_or(UiError::Protocol)?),
                offset: 0,
                digest: None,
                hash: Sha256::new(),
            });
        }
        let writer = promise(
            method(&handle, "createWritable")?
                .call0(&handle)
                .map_err(|_| UiError::Configuration)?,
        )
        .await?;
        Ok(Self {
            writer,
            native: None,
            offset: 0,
            digest: None,
            hash: Sha256::new(),
        })
    }
    pub async fn step(
        &mut self,
        client: &Client,
        source: &Download,
        total: u64,
        active: impl Fn() -> bool,
    ) -> Result<bool, UiError> {
        if !active() {
            return Ok(false);
        }
        if self.offset == total && self.digest.is_some() {
            return Ok(true);
        }
        if let Some(handle) = &self.native {
            #[derive(serde::Deserialize)]
            struct Receipt {
                offset: String,
                digest: String,
                finished: bool,
            }
            let receipt:Receipt=crate::desktop::invoke("desktop_download_step",&serde_json::json!({"handle":handle,"source":source,"total":total.to_string(),"offset":self.offset.to_string()})).await?;
            let offset = super::number(&receipt.offset).map_err(|_| UiError::Protocol)?;
            if offset != self.offset + (total - self.offset).min(super::CHUNK_BYTES)
                || receipt.finished != (offset == total)
                || !super::digest_valid(&receipt.digest)
            {
                return Err(UiError::Protocol);
            }
            self.offset = offset;
            self.digest = Some(receipt.digest);
            return Ok(receipt.finished);
        }
        let chunk = client
            .download_range(source, total, self.offset, self.digest.as_deref())
            .await?;
        if !active() {
            return Ok(false);
        }
        // Explicit position makes retry safe if a local write reports an error.
        let command = Object::new();
        for (key, value) in [
            ("type", JsValue::from_str("write")),
            ("position", JsValue::from_f64(self.offset as f64)),
            ("data", Uint8Array::from(chunk.bytes.as_slice()).into()),
        ] {
            Reflect::set(&command, &key.into(), &value).map_err(|_| UiError::Protocol)?;
        }
        promise(
            method(&self.writer, "write")?
                .call1(&self.writer, &command)
                .map_err(|_| UiError::Network)?,
        )
        .await?;
        self.hash.update(&chunk.bytes);
        self.offset += chunk.bytes.len() as u64;
        self.digest = Some(chunk.sha256);
        Ok(self.offset == total)
    }
    pub async fn pause(&self) -> Result<(), UiError> {
        if let Some(handle) = &self.native {
            crate::desktop::invoke(
                "desktop_pause_download",
                &serde_json::json!({"handle":handle}),
            )
            .await
        } else {
            Ok(())
        }
    }
    pub async fn finish(&self) -> Result<(), UiError> {
        if let Some(handle) = &self.native {
            return crate::desktop::invoke(
                "desktop_finish_download",
                &serde_json::json!({"handle":handle}),
            )
            .await;
        }
        let actual = format!("{:x}", self.hash.clone().finalize());
        if self.digest.as_deref() != Some(actual.as_str()) {
            return Err(UiError::Protocol);
        }
        promise(
            method(&self.writer, "close")?
                .call0(&self.writer)
                .map_err(|_| UiError::Network)?,
        )
        .await?;
        Ok(())
    }
    pub async fn abort(&self) -> bool {
        if let Some(handle) = &self.native {
            return crate::desktop::invoke::<()>(
                "desktop_discard_selection",
                &serde_json::json!({"handle":handle}),
            )
            .await
            .is_ok();
        }
        if let Ok(abort) = method(&self.writer, "abort")
            && let Ok(value) = abort.call0(&self.writer)
        {
            return promise(value).await.is_ok();
        }
        false
    }
}
