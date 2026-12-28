//! Real control-store session/challenge lifecycle. Explicit isolated credentials are
//! mandatory; session digests below are synthetic test values, never production tokens.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    sessions::{AuthLimits, ChallengeIssue, SessionIssue, SessionStoreError},
};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

fn configuration(prefix: &str) -> DatabaseConfig {
    DatabaseConfig::new(
        std::env::var(format!("OPENMIS_{prefix}_URL")).expect("Isolated session test URL required"),
        std::env::var(format!("OPENMIS_{prefix}_DATABASE")).unwrap(),
        std::env::var(format!("OPENMIS_{prefix}_ROLE")).unwrap(),
        2,
    )
    .unwrap()
}
fn digest(seed: u128) -> Vec<u8> {
    let mut bytes = seed.to_le_bytes().to_vec();
    bytes.extend_from_slice(&seed.to_be_bytes());
    bytes
}

#[tokio::test]
async fn sessions_and_single_use_challenges_survive_connections_and_revoke_immediately() {
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(
        &configuration("CONTROL_MIGRATION_TEST"),
        runtime.expected_role(),
    )
    .await
    .unwrap();
    let store = ControlStore::connect(runtime.clone()).await.unwrap();
    let peer = ControlStore::connect(runtime).await.unwrap();
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let principal = format!("session-test-{seed}");
    let id = format!("session-{seed}");
    let mut token = digest(seed);
    let limits = AuthLimits {
        max_sessions: 100_000,
        max_sessions_per_identity: 1,
        max_challenges: 1024,
    };
    let issued = store
        .issue_session(
            SessionIssue {
                provider_subject: "fixture-subject".into(),
                identity_expires_at: None,
                id: id.clone(),
                identity_id: principal.clone(),
                provider_id: "fixture".into(),
                mode: "bearer".into(),
                token_digest: token.clone(),
                csrf_secret: "csrf-fixture-secret-must-not-be-logged".into(),
                ttl_seconds: 60,
            },
            limits,
        )
        .await
        .unwrap();
    assert_eq!(issued.identity_id, principal);
    assert!(issued.expires_at > issued.server_now);
    assert!(!format!("{issued:?}").contains("csrf-fixture-secret"));
    assert_eq!(peer.lookup_session(&token).await.unwrap().unwrap().id, id);
    assert!(
        peer.lookup_session(&digest(seed + 1))
            .await
            .unwrap()
            .is_none()
    );
    let other = SessionIssue {
        provider_subject: "fixture-subject".into(),
        identity_expires_at: None,
        id: format!("extra-{seed}"),
        identity_id: principal.clone(),
        provider_id: "fixture".into(),
        mode: "bearer".into(),
        token_digest: digest(seed + 2),
        csrf_secret: "unused".into(),
        ttl_seconds: 60,
    };
    assert_eq!(
        peer.issue_session(other, limits).await.unwrap_err(),
        SessionStoreError::Capacity
    );
    let first_digest = digest(seed + 10);
    let second_digest = digest(seed + 11);
    let (first, second) = tokio::join!(
        store.rotate_session(&id, &token, &first_digest, "new-csrf-one"),
        peer.rotate_session(&id, &token, &second_digest, "new-csrf-two")
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_ne!(
        first.is_some(),
        second.is_some(),
        "only one concurrent rotation may win"
    );
    assert!(store.lookup_session(&token).await.unwrap().is_none());
    token = if first.is_some() {
        first_digest
    } else {
        second_digest
    };
    let refreshed = peer.lookup_session(&token).await.unwrap().unwrap();
    assert_eq!(refreshed.expires_at, issued.expires_at);
    store.revoke_session(&id).await.unwrap();
    assert!(peer.lookup_session(&token).await.unwrap().is_none());
    // Revocation persists independently of the connection that issued it.
    store.close().await;
    let reconnected = ControlStore::connect(configuration("CONTROL_RUNTIME_TEST"))
        .await
        .unwrap();
    assert!(reconnected.lookup_session(&token).await.unwrap().is_none());
    let challenge_id = format!("challenge-{seed}");
    let binding = digest(seed + 3);
    reconnected.issue_challenge(ChallengeIssue{id:challenge_id.clone(),provider_id:"fixture".into(),mode:"cookie".into(),transient:json!({"state":"fixture-state","nonce":"fixture-nonce","pkce_verifier":"fixture-pkce"}),browser_binding_digest:Some(binding.clone()),ttl_seconds:300},limits).await.unwrap();
    assert!(
        peer.claim_challenge(&challenge_id, None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        peer.claim_challenge(&challenge_id, Some(&digest(seed + 4)))
            .await
            .unwrap()
            .is_none()
    );
    let claimed = peer
        .claim_challenge(&challenge_id, Some(&binding))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.transient["state"], "fixture-state");
    assert!(!format!("{claimed:?}").contains("fixture-pkce"));
    assert!(
        reconnected
            .claim_challenge(&challenge_id, Some(&binding))
            .await
            .unwrap()
            .is_none()
    );
    peer.close().await;
    reconnected.close().await;
}

#[tokio::test]
async fn expired_sessions_and_challenges_are_unavailable() {
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(
        &configuration("CONTROL_MIGRATION_TEST"),
        runtime.expected_role(),
    )
    .await
    .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("expired-{seed}");
    let token = digest(seed);
    let limits = AuthLimits {
        max_sessions: 100_000,
        max_sessions_per_identity: 32,
        max_challenges: 1024,
    };
    store
        .issue_session(
            SessionIssue {
                provider_subject: "fixture-subject".into(),
                identity_expires_at: None,
                id: id.clone(),
                identity_id: id.clone(),
                provider_id: "fixture".into(),
                mode: "cookie".into(),
                token_digest: token.clone(),
                csrf_secret: "unused".into(),
                ttl_seconds: 60,
            },
            limits,
        )
        .await
        .unwrap();
    store
        .issue_challenge(
            ChallengeIssue {
                id: id.clone(),
                provider_id: "fixture".into(),
                mode: "bearer".into(),
                transient: json!({"state":"s","nonce":"n","pkce_verifier":"p"}),
                browser_binding_digest: None,
                ttl_seconds: 60,
            },
            limits,
        )
        .await
        .unwrap();
    // Deterministic expiry uses an explicit fixture-owner connection, not a sleep
    // or a production clock override that could extend an authenticated session.
    let admin = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL").unwrap())
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.session SET created_at=clock_timestamp()-interval '2 hours',expires_at=clock_timestamp()-interval '1 hour' WHERE id=$1").bind(&id).execute(&admin).await.unwrap();
    sqlx::query("UPDATE openmis_control.login_challenge SET created_at=clock_timestamp()-interval '2 hours',expires_at=clock_timestamp()-interval '1 hour' WHERE id=$1").bind(&id).execute(&admin).await.unwrap();
    assert!(store.lookup_session(&token).await.unwrap().is_none());
    assert!(store.claim_challenge(&id, None).await.unwrap().is_none());
    admin.close().await;
    store.close().await;
}
