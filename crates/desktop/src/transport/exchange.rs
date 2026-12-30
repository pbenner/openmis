use super::{BridgeResponse, response};
use crate::Error;
use openmis_ui::transport::ResponseBudget;

pub(super) async fn send(
    outgoing: reqwest::RequestBuilder,
    budget: ResponseBudget,
) -> Result<BridgeResponse, Error> {
    let mut incoming = outgoing.send().await.map_err(|_| Error::Network)?;
    let status = incoming.status().as_u16();
    if (300..400).contains(&status) {
        return Err(Error::InvalidResponse);
    }
    let headers = response::headers(incoming.headers())?;
    if incoming
        .content_length()
        .is_some_and(|n| n > budget.max_bytes() as u64)
    {
        return Err(Error::Capacity);
    }
    let mut body = Vec::new();
    while let Some(bytes) = incoming.chunk().await.map_err(|_| Error::Network)? {
        if body
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > budget.max_bytes())
        {
            return Err(Error::Capacity);
        }
        body.extend_from_slice(&bytes);
    }
    let body = String::from_utf8(body).map_err(|_| Error::InvalidResponse)?;
    Ok(BridgeResponse {
        status,
        headers,
        body,
    })
}
