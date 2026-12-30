//! Bounded binary HTTP available only to native selection/streaming code.
use super::{BridgeRequest, BridgeResponse, NativeClient, response};
use crate::{Error, credentials::SecretStore, transfers::CHUNK_BYTES};
use openmis_ui::{
    transfers::digest_valid,
    transport::{HttpBytesRequest, HttpBytesResponse},
};
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::OwnedSemaphorePermit;

pub(crate) struct FileResponse {
    pub reply: reqwest::Response,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub generation: u64,
    _slot: OwnedSemaphorePermit,
}

impl<S: SecretStore + 'static> NativeClient<S> {
    pub(crate) async fn open_file(
        &self,
        mut input: HttpBytesRequest,
    ) -> Result<FileResponse, Error> {
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Capacity)?;
        if input
            .body
            .as_ref()
            .is_some_and(|body| body.len() as u64 > CHUNK_BYTES)
        {
            return Err(Error::Capacity);
        }
        let digest = input.headers.remove("x-chunk-sha256");
        let (target, operation) = {
            let state = self.state.lock().map_err(|_| Error::Configuration)?;
            if !self.is_active() {
                return Err(Error::SessionExpired);
            }
            let target = state.policy.authorize(&BridgeRequest {
                method: input.method.into(),
                url: input.url,
                headers: input.headers.clone(),
                body: None,
            })?;
            let operation = state.policy.operation(input.method, &target)?;
            if !matches!(
                operation,
                "put_transfer_chunk"
                    | "download_dataset_file"
                    | "download_entity_file"
                    | "download_snapshot_file"
            ) {
                return Err(Error::Forbidden);
            }
            state.policy.require_operation(operation)?;
            if operation == "put_transfer_chunk" {
                if digest.as_deref().is_none_or(|v| !digest_valid(v))
                    || input.body.as_ref().is_none_or(Vec::is_empty)
                {
                    return Err(Error::InvalidRange);
                }
            } else if digest.is_some() || input.body.is_some() {
                return Err(Error::Forbidden);
            }
            (target, operation)
        };
        let state = self.state.clone();
        let (token, generation) = tokio::task::spawn_blocking(move || {
            let mut state = state.lock().map_err(|_| Error::Configuration)?;
            if !state.active.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(Error::SessionExpired);
            }
            if !state.restored {
                state.vault.restore()?;
                state.restored = true;
            }
            Ok((state.vault.authorization()?, state.vault.generation()))
        })
        .await
        .map_err(|_| Error::Configuration)??;
        let method =
            reqwest::Method::from_bytes(input.method.as_bytes()).map_err(|_| Error::Forbidden)?;
        let mut request = self.client.request(method, target);
        if input.method == "PUT" {
            request = request.timeout(Duration::from_secs(60));
        }
        for (name, value) in input.headers {
            request = request.header(name, value);
        }
        if let Some(token) = token {
            let mut value = reqwest::header::HeaderValue::from_str(&token)
                .map_err(|_| Error::CredentialStore)?;
            value.set_sensitive(true);
            request = request.header(reqwest::header::AUTHORIZATION, value);
        }
        if let Some(digest) = digest {
            request = request.header("x-chunk-sha256", digest);
        }
        if let Some(body) = input.body {
            request = request.body(body);
        }
        let reply = request.send().await.map_err(|_| Error::Network)?;
        if reply.status().is_redirection() {
            return Err(Error::Forbidden);
        }
        let status = reply.status().as_u16();
        let mut headers = response::headers(reply.headers())?;
        for key in ["x-content-sha256", "accept-ranges"] {
            if let Some(value) = reply.headers().get(key) {
                let value = value.to_str().map_err(|_| Error::InvalidResponse)?;
                if value.len() > 128 {
                    return Err(Error::InvalidResponse);
                }
                headers.insert(key.into(), value.into());
            }
        }
        let state = self.state.clone();
        tokio::task::spawn_blocking(move || {
            response::observe(
                &state,
                operation,
                generation,
                BridgeResponse {
                    status,
                    headers: BTreeMap::new(),
                    body: String::new(),
                },
                false,
            )
        })
        .await
        .map_err(|_| Error::Configuration)??;
        Ok(FileResponse {
            reply,
            status,
            headers,
            generation,
            _slot: slot,
        })
    }
    pub(crate) fn file_session<T>(
        &self,
        generation: u64,
        apply: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let state = self.state.lock().map_err(|_| Error::Configuration)?;
        if !self.is_active() || !state.vault.current(generation) {
            return Err(Error::SessionExpired);
        }
        apply()
    }
    pub(crate) async fn file_work<T: Send + 'static>(
        &self,
        generation: u64,
        apply: impl FnOnce() -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let state = self.state.clone();
        tokio::task::spawn_blocking(move || {
            let state = state.lock().map_err(|_| Error::Configuration)?;
            if !state.active.load(std::sync::atomic::Ordering::SeqCst)
                || !state.vault.current(generation)
            {
                return Err(Error::SessionExpired);
            }
            apply()
        })
        .await
        .map_err(|_| Error::Configuration)?
    }
    pub(crate) async fn bytes(&self, input: HttpBytesRequest) -> Result<HttpBytesResponse, Error> {
        let mut response = self.open_file(input).await?;
        let reply = &mut response.reply;
        if reply.content_length().is_some_and(|n| n > CHUNK_BYTES) {
            return Err(Error::Capacity);
        }
        // Content length is checked above. Reserve exactly that capacity when
        // known; geometric Vec growth can otherwise exceed the payload bound.
        let mut body = Vec::with_capacity(reply.content_length().unwrap_or(0) as usize);
        while let Some(chunk) = reply.chunk().await.map_err(|_| Error::Network)? {
            let needed = body
                .len()
                .checked_add(chunk.len())
                .filter(|n| *n as u64 <= CHUNK_BYTES)
                .ok_or(Error::Capacity)?;
            if needed > body.capacity() {
                let capacity = needed.max(body.capacity() * 2).min(CHUNK_BYTES as usize);
                body.reserve_exact(capacity - body.len());
            }
            body.extend_from_slice(&chunk);
        }
        self.file_session(response.generation, || Ok(()))?;
        Ok(HttpBytesResponse {
            status: response.status,
            headers: response.headers,
            body,
        })
    }
}
