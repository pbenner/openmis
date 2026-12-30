//! Local, isolated OIDC peer for native SDK protocol acceptance. Test consent is
//! automatic for one configured native subject; application replies are untouched.
use axum::{
    Form, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::Redirect,
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use openidconnect::{
    AccessToken,
    core::{CoreHmacKey, CoreIdToken, CoreIdTokenClaims, CoreJwsSigningAlgorithm},
};
use openmis_server::auth::sessions::random_secret;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CLIENT: &str = "native-sdk-fixture";
const SECRET_SOURCE: &str = "OPENMIS_FIXTURE_OIDC_SECRET";
struct Code {
    nonce: String,
    challenge: String,
    issued: Instant,
}
struct Provider {
    issuer: String,
    redirect: String,
    secret: String,
    codes: Mutex<BTreeMap<String, Code>>,
}
pub(super) struct Fixture {
    pub issuer: String,
    pub socket: PathBuf,
    pub secrets: BTreeMap<String, String>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}
impl Fixture {
    pub async fn start(root: &Path, origin: &str) -> Result<Self, String> {
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| "Cannot bind fixture identity peer")?;
        let issuer = format!(
            "http://{}",
            tcp.local_addr()
                .map_err(|_| "Identity peer address missing")?
        );
        let socket = root.join("identity-provider.sock");
        let unix = tokio::net::UnixListener::bind(&socket)
            .map_err(|_| "Cannot bind private identity peer socket")?;
        let secret = random_secret();
        let state = Arc::new(Provider {
            issuer: issuer.clone(),
            redirect: format!("{origin}/login/callback"),
            secret: secret.clone(),
            codes: Mutex::new(BTreeMap::new()),
        });
        let metadata = json!({"issuer":issuer,"authorization_endpoint":format!("{issuer}/authorize"),"token_endpoint":format!("{issuer}/token"),"jwks_uri":format!("{issuer}/keys"),"response_types_supported":["code"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["HS256"],"code_challenge_methods_supported":["S256"]});
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || {
                    let metadata = metadata.clone();
                    async move { Json(metadata) }
                }),
            )
            .route("/keys", get(|| async { Json(json!({"keys":[]})) }))
            .route("/authorize", get(authorize))
            .route("/token", post(token))
            .with_state(state);
        let local = app.clone();
        let tasks = vec![
            tokio::spawn(async move {
                let _ = axum::serve(tcp, app).await;
            }),
            tokio::spawn(async move {
                let _ = axum::serve(unix, local).await;
            }),
        ];
        Ok(Self {
            issuer,
            socket,
            secrets: BTreeMap::from([(SECRET_SOURCE.into(), secret)]),
            tasks,
        })
    }
    pub fn configuration(&self, origin: &str) -> Value {
        json!({"id":"controlled-access","label":"Isolated native SDK identity peer","kind":"oidc","endpoint":self.issuer,"client_id":CLIENT,"client_secret_env":SECRET_SOURCE,"redirect_uri":format!("{origin}/login/callback"),"allow_loopback_plaintext":true})
    }
}
async fn authorize(
    State(state): State<Arc<Provider>>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Redirect, StatusCode> {
    let value = |name| {
        query
            .get(name)
            .map(String::as_str)
            .ok_or(StatusCode::BAD_REQUEST)
    };
    if value("client_id")? != CLIENT
        || value("response_type")? != "code"
        || value("redirect_uri")? != state.redirect
        || value("code_challenge_method")? != "S256"
        || !value("scope")?.split_whitespace().any(|s| s == "openid")
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let nonce = value("nonce")?;
    let challenge = value("code_challenge")?;
    let caller_state = value("state")?;
    if nonce.is_empty()
        || nonce.len() > 1024
        || challenge.len() != 43
        || caller_state.is_empty()
        || caller_state.len() > 1024
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut codes = state
        .codes
        .lock()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    codes.retain(|_, code| code.issued.elapsed() < Duration::from_secs(120));
    if codes.len() >= 32 {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    let code = random_secret();
    codes.insert(
        code.clone(),
        Code {
            nonce: nonce.into(),
            challenge: challenge.into(),
            issued: Instant::now(),
        },
    );
    let mut callback =
        url::Url::parse(&state.redirect).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    callback
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", caller_state);
    Ok(Redirect::to(callback.as_str()))
}
async fn token(
    State(state): State<Arc<Provider>>,
    headers: HeaderMap,
    Form(form): Form<BTreeMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let authorization = format!(
        "Basic {}",
        STANDARD.encode(format!("{CLIENT}:{}", state.secret))
    );
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(authorization.as_str())
        || form.get("grant_type").map(String::as_str) != Some("authorization_code")
        || form.get("redirect_uri") != Some(&state.redirect)
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let key = form.get("code").ok_or(StatusCode::BAD_REQUEST)?;
    let verifier = form.get("code_verifier").ok_or(StatusCode::BAD_REQUEST)?;
    let code = state
        .codes
        .lock()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .remove(key)
        .ok_or(StatusCode::BAD_REQUEST)?;
    if code.issued.elapsed() >= Duration::from_secs(120)
        || URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) != code.challenge
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .as_secs();
    let claims: CoreIdTokenClaims = serde_json::from_value(json!({"iss":state.issuer,"aud":[CLIENT],"sub":"fixture_admin","exp":now+300,"iat":now,"nonce":code.nonce})).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let access = AccessToken::new(random_secret());
    let id = CoreIdToken::new(
        claims,
        &CoreHmacKey::new(state.secret.as_bytes()),
        CoreJwsSigningAlgorithm::HmacSha256,
        Some(&access),
        None,
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        json!({"access_token":access.secret(),"token_type":"Bearer","id_token":id.to_string()}),
    ))
}
