use super::{BridgeResponse, Session};
use crate::{Error, credentials::SecretStore};
use openmis_contracts::{Wire, dto, values::Presence};
use openmis_ui::transport::ResponseBudget;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::Ordering},
};

pub(super) fn public_operation(operation: &str) -> bool {
    matches!(
        operation,
        "list_auth_providers" | "create_session" | "complete_session"
    )
}
pub(super) fn bootstrap_operation(operation: &str) -> bool {
    public_operation(operation)
        || matches!(
            operation,
            "get_session" | "refresh_session" | "delete_session" | "get_capabilities"
        )
}
pub(super) fn budget(operation: &str, proposals: bool, transfers: bool) -> ResponseBudget {
    match operation {
        "get_schema_release" | "export_model_bundle" => ResponseBudget::CatalogRelease,
        "list_model_applications" => ResponseBudget::ModelApplications,
        "export_schema_review_package" => ResponseBudget::SchemaReviewPackage,
        "list_schema_proposals" | "get_schema_proposal" => ResponseBudget::SchemaProposal,
        "create_schema_proposal" | "update_schema_proposal" | "check_schema_proposal_review" => {
            ResponseBudget::ProposalOperation
        }
        "get_operation" | "list_operations" | "cancel_operation" if proposals => {
            ResponseBudget::ProposalOperation
        }
        "get_operation" | "list_operations" | "cancel_operation" if transfers => {
            ResponseBudget::Transfer
        }
        "create_transfer"
        | "get_transfer"
        | "list_transfer_chunks"
        | "finalize_transfer"
        | "cancel_transfer" => ResponseBudget::Transfer,
        _ => ResponseBudget::Ordinary,
    }
}
pub(super) fn headers(
    input: &reqwest::header::HeaderMap,
) -> Result<BTreeMap<String, String>, Error> {
    let mut output = BTreeMap::new();
    for name in [
        "etag",
        "content-type",
        "content-range",
        "content-length",
        "retry-after",
        "cache-control",
    ] {
        let mut values = input.get_all(name).iter();
        if let Some(value) = values.next() {
            if name == "content-type" && values.next().is_some() {
                return Err(Error::InvalidResponse);
            }
            let value = value.to_str().map_err(|_| Error::InvalidResponse)?;
            if value.len() > 4096 {
                return Err(Error::Capacity);
            }
            output.insert(name.into(), value.into());
        }
    }
    Ok(output)
}

#[test]
fn repeated_content_type_is_rejected_before_flattening() {
    use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
    let mut fields = HeaderMap::new();
    let value = "application/octet-stream; charset=utf-8";
    fields.append(CONTENT_TYPE, HeaderValue::from_static(value));
    assert_eq!(headers(&fields).unwrap()["content-type"], value);
    fields.append(CONTENT_TYPE, HeaderValue::from_static("text/html"));
    assert!(matches!(headers(&fields), Err(Error::InvalidResponse)));
}

pub(super) fn observe<S: SecretStore>(
    state: &Arc<Mutex<Session<S>>>,
    operation: &str,
    generation: u64,
    mut reply: BridgeResponse,
    native_login: bool,
) -> Result<BridgeResponse, Error> {
    let mut state = state.lock().map_err(|_| Error::Configuration)?;
    if !state.active.load(Ordering::SeqCst) || !state.vault.current(generation) {
        return Err(Error::SessionExpired);
    }
    if reply.status == 401 {
        state.policy.invalidate();
        let _ = state.vault.clear();
        state.restored = true;
        return Err(Error::SessionExpired);
    }
    if !(200..300).contains(&reply.status) {
        return Ok(reply);
    }
    if matches!(
        operation,
        "create_session" | "complete_session" | "refresh_session"
    ) {
        let session = if operation == "create_session" {
            match dto::SessionInitiation::from_json(&reply.body)
                .map_err(|_| Error::InvalidResponse)?
            {
                dto::SessionInitiation::Variant1(session) if !native_login => session,
                dto::SessionInitiation::Variant2(_) if native_login => return Ok(reply),
                _ => return Err(Error::InvalidResponse),
            }
        } else {
            dto::Session::from_json(&reply.body).map_err(|_| Error::InvalidResponse)?
        };
        state.restored = true;
        state.policy.invalidate();
        let session = state.vault.accept(session)?;
        reply.body = session.to_json().map_err(|_| Error::InvalidResponse)?;
        // The redacted body is shorter; do not expose its old byte count.
        reply.headers.remove("content-length");
    } else if operation == "get_session" {
        let session = match dto::Session::from_json(&reply.body) {
            Ok(session) => session,
            Err(_) => {
                state.policy.invalidate();
                let _ = state.vault.clear();
                state.restored = true;
                return Err(Error::InvalidResponse);
            }
        };
        if session.mode != dto::SessionMode::Bearer
            || !session.identity.active
            || !matches!(session.access_token, Presence::Missing)
        {
            state.policy.invalidate();
            let _ = state.vault.clear();
            state.restored = true;
            return Err(Error::InvalidResponse);
        }
    } else if operation == "get_capabilities" {
        state.policy.invalidate();
        let capabilities =
            dto::Capabilities::from_json(&reply.body).map_err(|_| Error::InvalidResponse)?;
        state
            .policy
            .negotiate(&capabilities.api_version, &capabilities.operations)?;
    }
    Ok(reply)
}
