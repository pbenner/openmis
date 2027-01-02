use axum::{
    Form, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use openidconnect::{
    AccessToken,
    core::{CoreHmacKey, CoreIdToken, CoreIdTokenClaims, CoreJwsSigningAlgorithm},
};
use openmis_server::auth::providers::oidc::{OidcChallenge, OidcProvider};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

pub const SECRET: &str = "fixture-client-secret-used-only-in-this-local-test";
pub const REDIRECT: &str = "https://research.example/callback";
struct TokenState {
    response: Value,
    verifier: String,
}
pub struct Fixture {
    pub issuer: String,
    token: Arc<Mutex<TokenState>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Fixture {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let metadata = json!({"issuer":issuer,"authorization_endpoint":format!("{issuer}/authorize"),"token_endpoint":format!("{issuer}/token"),"jwks_uri":format!("{issuer}/keys"),"response_types_supported":["code"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["HS256"]});
        let token = Arc::new(Mutex::new(TokenState {
            response: Value::Null,
            verifier: String::new(),
        }));
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || {
                    let metadata = metadata.clone();
                    async move { Json(metadata) }
                }),
            )
            .route("/keys", get(|| async { Json(json!({"keys":[]})) }))
            .route("/token", post(token_response))
            .with_state(Arc::clone(&token));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            issuer,
            token,
            task,
        }
    }
    #[allow(dead_code)] // Used by the provider protocol suite, shared with HTTP integration.
    pub async fn client(&self) -> OidcProvider {
        OidcProvider::discover(
            self.issuer.clone(),
            "fixture-client".into(),
            Some(SECRET.into()),
            REDIRECT.into(),
            5,
            true,
        )
        .await
        .unwrap()
    }
    pub fn response(&self, challenge: &OidcChallenge, variant: &str) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut claims = json!({"iss":self.issuer,"aud":["fixture-client"],"sub":"stable-subject","exp":now+300,"iat":now,"nonce":challenge.nonce});
        match variant {
            "unrelated" => claims["sub"] = json!("unrelated-subject"),
            "expired" => claims["exp"] = json!(now - 60),
            "issuer" => claims["iss"] = json!(format!("{}/different", self.issuer)),
            "audience" => claims["aud"] = json!(["another-client"]),
            "nonce" => claims["nonce"] = json!("other-nonce"),
            _ => {}
        }
        let claims: CoreIdTokenClaims = serde_json::from_value(claims).unwrap();
        let access = AccessToken::new("fixture-access-token".into());
        let key = CoreHmacKey::new(if variant == "signature" {
            b"unrelated-fixture-key".as_slice()
        } else {
            SECRET.as_bytes()
        });
        let token = CoreIdToken::new(
            claims,
            &key,
            CoreJwsSigningAlgorithm::HmacSha256,
            Some(&access),
            None,
        )
        .unwrap();
        let mut state = self.token.lock().unwrap();
        state.verifier = challenge.pkce_verifier.clone();
        state.response = json!({"access_token":if variant=="access_hash" {"different-token"} else {access.secret()},"token_type":"Bearer","id_token":token.to_string()});
    }
}
async fn token_response(
    State(state): State<Arc<Mutex<TokenState>>>,
    Form(form): Form<BTreeMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let state = state.lock().unwrap();
    if form.get("grant_type").map(String::as_str) != Some("authorization_code")
        || form.get("code").map(String::as_str) != Some("fixture-code")
        || form.get("code_verifier") != Some(&state.verifier)
        || form.get("redirect_uri").map(String::as_str) != Some(REDIRECT)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(Json(state.response.clone()))
}
