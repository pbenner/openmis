//! Independently issued sessions for an existing, explicitly bound fixture identity.
use super::{services::Context, settings::LoadSessions};
use openmis_coordination::{control::ControlStore, sessions::SessionIssue};
use openmis_server::auth::{
    sessions::{random_secret, token_digest},
    settings::AuthConfig,
};
use serde_json::json;
use std::{io::Write, os::unix::fs::OpenOptionsExt};

pub(super) async fn issue(
    selected: &LoadSessions,
    config: &AuthConfig,
    context: &Context,
    store: &ControlStore,
    lifetime: u32,
) -> Result<(), String> {
    if !(1..=500).contains(&selected.count)
        || lifetime < 3600
        || !selected.output.is_absolute()
        || config.limits.max_sessions_per_identity < selected.count
    {
        return Err(
            "Explicit load sessions require sufficient configured capacity and lifetime".into(),
        );
    }
    let mut bindings = config
        .bindings
        .iter()
        .filter(|b| b.native_user_name == selected.native_user_name);
    let binding = bindings.next().ok_or("Load identity binding missing")?;
    if bindings.next().is_some() {
        return Err("Load identity binding is ambiguous".into());
    }
    let identity = context
        .access
        .by_name(&selected.native_user_name)
        .await
        .map_err(|_| "Native load identity unavailable")?
        .ok_or("Native load identity missing")?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&selected.output)
        .map_err(|_| "Fresh private load session output required")?;
    let mut sessions = Vec::new();
    for _ in 0..selected.count {
        let token = random_secret();
        let session = store
            .issue_session(
                SessionIssue {
                    id: random_secret(),
                    identity_id: identity.identity.id.clone(),
                    provider_id: binding.provider_id.clone(),
                    provider_subject: binding.subject.clone(),
                    mode: "bearer".into(),
                    token_digest: token_digest(&token),
                    csrf_secret: random_secret(),
                    ttl_seconds: lifetime,
                    identity_expires_at: None,
                },
                config.limits,
            )
            .await
            .map_err(|_| "Cannot issue a controlled load session")?;
        sessions.push(json!({"id":session.id,"identity_id":session.identity_id,"token":token}));
    }
    let bytes = serde_json::to_vec(&sessions).map_err(|_| "Cannot encode load sessions")?;
    output
        .write_all(&bytes)
        .and_then(|()| output.sync_all())
        .map_err(|_| "Cannot persist load sessions".into())
}
