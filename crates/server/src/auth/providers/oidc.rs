//! Authorization-code/PKCE using openidconnect's issuer, audience, signature, nonce,
//! expiry and access-token-hash validation. The session layer persists and consumes
//! challenges once; provider tokens are never public OpenMIS bearer sessions.
use super::{ProviderError, loopback};
use openidconnect::{
    AccessTokenHash, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet,
    EndpointNotSet, EndpointSet, HttpRequest, HttpResponse, IssuerUrl, JwsSigningAlgorithm, Nonce,
    OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, PrivateSigningKey, RedirectUrl,
    TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreHmacKey, CoreProviderMetadata},
};
use serde::{Deserialize, Serialize};
use std::{io, time::Duration};

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

// Deliberately no Debug: durable transient challenge fields are secret.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OidcChallenge {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
}
pub struct OidcProvider {
    issuer: IssuerUrl,
    client_id: ClientId,
    secret: Option<ClientSecret>,
    redirect: RedirectUrl,
    allow_loopback_http: bool,
    http: reqwest::Client,
    client: Client,
}

fn endpoint(url: &url::Url, allow_loopback_http: bool) -> Result<(), ProviderError> {
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || (allow_loopback_http && url.scheme() == "http" && loopback(url)))
    {
        return Err(ProviderError::Configuration);
    }
    Ok(())
}
async fn request(
    http: &reqwest::Client,
    allow_loopback_http: bool,
    input: HttpRequest,
) -> Result<HttpResponse, io::Error> {
    let failure = || io::Error::other("provider_http_failed");
    let url = url::Url::parse(&input.uri().to_string()).map_err(|_| failure())?;
    endpoint(&url, allow_loopback_http).map_err(|_| failure())?;
    let (parts, body) = input.into_parts();
    let mut response = http
        .request(parts.method, url)
        .headers(parts.headers)
        .body(body)
        .send()
        .await
        .map_err(|_| failure())?;
    let mut result = axum::http::Response::builder().status(response.status());
    *result.headers_mut().ok_or_else(failure)? = response.headers().clone();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| failure())? {
        if bytes.len() + chunk.len() > 1_048_576 {
            return Err(failure());
        }
        bytes.extend_from_slice(&chunk);
    }
    result.body(bytes).map_err(|_| failure())
}
// A concrete transport exposes a Send future to both OIDC and Axum. Using an
// unconstrained closure here leaves the library's higher-ranked future lifetime
// opaque to the server's Send requirement.
struct Transport {
    http: reqwest::Client,
    allow_loopback_http: bool,
}
impl<'c> openidconnect::AsyncHttpClient<'c> for Transport {
    type Error = io::Error;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<HttpResponse, io::Error>> + Send + 'c>,
    >;
    fn call(&'c self, input: HttpRequest) -> Self::Future {
        Box::pin(request(&self.http, self.allow_loopback_http, input))
    }
}
impl OidcProvider {
    pub async fn discover(
        issuer: String,
        client_id: String,
        secret: Option<String>,
        redirect: String,
        timeout_seconds: u64,
        allow_loopback_http: bool,
    ) -> Result<Self, ProviderError> {
        let issuer = IssuerUrl::new(issuer).map_err(|_| ProviderError::Configuration)?;
        let redirect = RedirectUrl::new(redirect).map_err(|_| ProviderError::Configuration)?;
        endpoint(issuer.url(), allow_loopback_http)?;
        endpoint(redirect.url(), allow_loopback_http)?;
        if issuer.url().query().is_some()
            || client_id.is_empty()
            || !(1..=60).contains(&timeout_seconds)
        {
            return Err(ProviderError::Configuration);
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(timeout_seconds))
            .connect_timeout(Duration::from_secs(timeout_seconds))
            .build()
            .map_err(|_| ProviderError::Configuration)?;
        let client_id = ClientId::new(client_id);
        let secret = secret.map(ClientSecret::new);
        let client = Self::discover_client(
            &http,
            allow_loopback_http,
            issuer.clone(),
            client_id.clone(),
            secret.clone(),
            redirect.clone(),
        )
        .await?;
        Ok(Self {
            issuer,
            client_id,
            secret,
            redirect,
            allow_loopback_http,
            http,
            client,
        })
    }
    async fn discover_client(
        http: &reqwest::Client,
        allow: bool,
        issuer: IssuerUrl,
        client_id: ClientId,
        secret: Option<ClientSecret>,
        redirect: RedirectUrl,
    ) -> Result<Client, ProviderError> {
        let transport = Transport {
            http: http.clone(),
            allow_loopback_http: allow,
        };
        let metadata = CoreProviderMetadata::discover_async(issuer, &transport)
            .await
            .map_err(|_| ProviderError::Unavailable)?;
        endpoint(metadata.authorization_endpoint().url(), allow)?;
        endpoint(
            metadata
                .token_endpoint()
                .ok_or(ProviderError::UnsupportedMode)?
                .url(),
            allow,
        )?;
        Ok(
            CoreClient::from_provider_metadata(metadata, client_id, secret)
                .set_redirect_uri(redirect),
        )
    }
    pub fn begin(
        &self,
        requested_redirect: &str,
    ) -> Result<(String, OidcChallenge), ProviderError> {
        if requested_redirect != self.redirect.as_str() {
            return Err(ProviderError::Rejected);
        }
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = self
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .set_pkce_challenge(challenge)
            .url();
        Ok((
            url.to_string(),
            OidcChallenge {
                state: state.secret().clone(),
                nonce: nonce.secret().clone(),
                pkce_verifier: verifier.secret().clone(),
            },
        ))
    }
    pub async fn complete(
        &self,
        challenge: OidcChallenge,
        supplied_state: &str,
        code: String,
    ) -> Result<String, ProviderError> {
        if code.is_empty()
            || code.len() > 16384
            || supplied_state.len() > 4096
            || CsrfToken::new(challenge.state) != CsrfToken::new(supplied_state.into())
        {
            return Err(ProviderError::Rejected);
        }
        // Refresh discovery/JWK metadata for each completion so provider key rotation
        // is honored without accepting an unverified token or retaining keys forever.
        let client = Self::discover_client(
            &self.http,
            self.allow_loopback_http,
            self.issuer.clone(),
            self.client_id.clone(),
            self.secret.clone(),
            self.redirect.clone(),
        )
        .await?;
        let transport = Transport {
            http: self.http.clone(),
            allow_loopback_http: self.allow_loopback_http,
        };
        let response = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|_| ProviderError::UnsupportedMode)?
            .set_pkce_verifier(PkceCodeVerifier::new(challenge.pkce_verifier))
            .request_async(&transport)
            .await
            .map_err(|_| ProviderError::Rejected)?;
        let token = response.id_token().ok_or(ProviderError::Rejected)?;
        let verifier = client.id_token_verifier();
        let nonce = Nonce::new(challenge.nonce);
        let claims = token
            .claims(&verifier, &nonce)
            .map_err(|_| ProviderError::Rejected)?;
        if let Some(expected) = claims.access_token_hash() {
            let algorithm = token.signing_alg().map_err(|_| ProviderError::Rejected)?;
            // HMAC uses the confidential client's shared secret; it is deliberately
            // absent from the provider's public JWK set. Signature/claims verification
            // above already uses this same library-managed confidential-client key.
            let symmetric_key = if algorithm.uses_shared_secret() {
                Some(
                    CoreHmacKey::new(
                        self.secret
                            .as_ref()
                            .ok_or(ProviderError::Rejected)?
                            .secret()
                            .as_bytes(),
                    )
                    .as_verification_key(),
                )
            } else {
                None
            };
            let key = match symmetric_key.as_ref() {
                Some(key) => key,
                None => token
                    .signing_key(&verifier)
                    .map_err(|_| ProviderError::Rejected)?,
            };
            let actual = AccessTokenHash::from_token(response.access_token(), algorithm, key)
                .map_err(|_| ProviderError::Rejected)?;
            if actual != *expected {
                return Err(ProviderError::Rejected);
            }
        }
        Ok(claims.subject().as_str().to_owned())
    }
}
