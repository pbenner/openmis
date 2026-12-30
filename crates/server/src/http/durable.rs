//! Shared strict transport for small control requests and bounded workflow drafts.
use super::{
    ServiceState, mutations,
    native::{self, Failure},
};
use axum::{body::to_bytes, extract::Request};
use openmis_contracts::{Wire, values::StrongEtag};
use openmis_coordination::operation::{OperationRequest, RequestIdentity};
use std::collections::BTreeMap;

pub(super) async fn request<T: Wire + Send + 'static>(
    state: &ServiceState,
    actor: String,
    route: (&str, String),
    conditional: bool,
    max_bytes: usize,
    request: Request,
) -> Result<OperationRequest, Failure> {
    let (operation_id, target) = route;
    native::id(&target)?;
    native::query(request.uri().query(), &[])?;
    let key = mutations::header(request.headers(), "idempotency-key")?
        .ok_or(Failure::Invalid)?
        .to_owned();
    if !(16..=128).contains(&key.len()) || key.contains('\0') {
        return Err(Failure::Invalid);
    }
    let mut preconditions = BTreeMap::new();
    let supplied = mutations::header(request.headers(), "if-match")?;
    if conditional {
        let etag =
            StrongEtag::parse(supplied.ok_or(Failure::Required)?).map_err(|_| Failure::Invalid)?;
        preconditions.insert(target.clone(), etag.revision().to_owned());
    } else if supplied.is_some() {
        return Err(Failure::Invalid);
    }
    let media = mutations::header(request.headers(), "content-type")?.ok_or(Failure::MediaType)?;
    if !media
        .split(';')
        .next()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(Failure::MediaType);
    }
    let bytes = to_bytes(
        request.into_body(),
        state.settings.max_request_bytes.min(max_bytes),
    )
    .await
    .map_err(|_| Failure::Capacity)?;
    let slot = state
        .decoding
        .clone()
        .try_acquire_owned()
        .map_err(|_| Failure::Capacity)?;
    let payload = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let text = std::str::from_utf8(&bytes).map_err(|_| Failure::Invalid)?;
        let value = T::from_json(text).map_err(|_| Failure::Invalid)?;
        serde_json::to_value(value).map_err(|_| Failure::Invalid)
    })
    .await
    .map_err(|_| Failure::Unavailable)??;
    Ok(OperationRequest {
        principal: actor,
        idempotency_key: key,
        identity: RequestIdentity {
            operation_id: operation_id.into(),
            target,
            preconditions,
            payload,
        },
    })
}
