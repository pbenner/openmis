//! Provider interoperability tests. OIDC serves signed fixture tokens through the
//! real discovery/JWK/token protocol; LDAP uses an explicitly supplied real server.
mod oidc_fixture;
use oidc_fixture::{Fixture, REDIRECT, SECRET};
use openmis_server::auth::providers::{ProviderError, ldap::LdapProvider, oidc::OidcProvider};
use std::collections::BTreeMap;

#[tokio::test]
async fn oidc_discovery_pkce_and_verified_subject_roundtrip() {
    let fixture = Fixture::start().await;
    let client = fixture.client().await;
    let (url, challenge) = client.begin(REDIRECT).unwrap();
    let url = url::Url::parse(&url).unwrap();
    let params: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(params["code_challenge_method"], "S256");
    assert_eq!(params["state"], challenge.state);
    assert_eq!(params["nonce"], challenge.nonce);
    fixture.response(&challenge, "valid");
    let state = challenge.state.clone();
    assert_eq!(
        client
            .complete(challenge, &state, "fixture-code".into())
            .await
            .unwrap(),
        "stable-subject"
    );
}

#[tokio::test]
async fn oidc_rejects_mismatched_redirect_state_and_token_claims() {
    let fixture = Fixture::start().await;
    let client = fixture.client().await;
    assert!(client.begin("https://other.example/callback").is_err());
    let (_, challenge) = client.begin(REDIRECT).unwrap();
    assert_eq!(
        client
            .complete(challenge, "wrong-state", "fixture-code".into())
            .await,
        Err(ProviderError::Rejected)
    );
    for variant in [
        "expired",
        "issuer",
        "audience",
        "nonce",
        "signature",
        "access_hash",
    ] {
        let (_, challenge) = client.begin(REDIRECT).unwrap();
        fixture.response(&challenge, variant);
        let state = challenge.state.clone();
        assert_eq!(
            client
                .complete(challenge, &state, "fixture-code".into())
                .await,
            Err(ProviderError::Rejected),
            "{variant}"
        );
    }
}

#[tokio::test]
async fn plaintext_provider_transport_requires_explicit_loopback_fixture_setting() {
    let fixture = Fixture::start().await;
    assert!(
        OidcProvider::discover(
            fixture.issuer.clone(),
            "fixture-client".into(),
            Some(SECRET.into()),
            REDIRECT.into(),
            5,
            false
        )
        .await
        .is_err()
    );
    assert!(LdapProvider::new("ldap://127.0.0.1:12345".into(), false, 5, false).is_err());
    assert!(LdapProvider::new("ldap://192.0.2.1:12345".into(), false, 5, true).is_err());
}

#[tokio::test]
async fn ldap_real_server_accepts_valid_credentials_and_denies_anonymous_or_wrong_credentials() {
    let endpoint =
        std::env::var("OPENMIS_LDAP_TEST_URL").expect("Set real isolated LDAP fixture URL");
    let dn = std::env::var("OPENMIS_LDAP_TEST_DN").expect("Set fixture DN");
    let password = std::env::var("OPENMIS_LDAP_TEST_PASSWORD").expect("Set fixture password");
    let provider = LdapProvider::new(endpoint.clone(), false, 5, true).unwrap();
    assert_eq!(provider.authenticate(&dn, &password).await.unwrap(), dn);
    assert_eq!(
        provider
            .authenticate(&dn, "incorrect-fixture-password")
            .await,
        Err(ProviderError::Rejected)
    );
    assert_eq!(
        provider.authenticate(&dn, "").await,
        Err(ProviderError::Rejected)
    );
    assert_eq!(
        provider.authenticate("", &password).await,
        Err(ProviderError::Rejected)
    );
    // The fixture has no TLS listener/certificate. Neither secured mode may silently
    // fall back to plaintext; exercise explicit TLS provider assembly as well.
    let start_tls = LdapProvider::new(endpoint.clone(), true, 2, false).unwrap();
    assert_eq!(
        start_tls.authenticate(&dn, &password).await,
        Err(ProviderError::Unavailable)
    );
    let ldaps =
        LdapProvider::new(endpoint.replacen("ldap:", "ldaps:", 1), false, 2, false).unwrap();
    assert_eq!(
        ldaps.authenticate(&dn, &password).await,
        Err(ProviderError::Unavailable)
    );
}
