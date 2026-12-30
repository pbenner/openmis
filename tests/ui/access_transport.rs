use super::*;
use openmis_contracts::values::{Nullable, Presence};

#[tokio::test]
async fn all_access_routes_share_csrf_conditional_and_safe_denial_behavior() {
    let problem = r#"{"type":"about:blank","title":"Forbidden","status":403,"detail":"Access denied.","code":"forbidden","trace_id":"fixture","field_errors":[]}"#;
    let session = r#"{"id":"session","identity":{"id":"actor","revision":"1","user_name":"admin","display_name":"Administrator","active":true},"expires_at":"2026-12-29T00:00:00Z","mode":"cookie"}"#;
    let mut replies = VecDeque::from([HttpResponse {
        status: 200,
        headers: BTreeMap::from([("x-csrf-token".into(), "csrf".into())]),
        body: session.into(),
    }]);
    replies.extend((0..17).map(|_| HttpResponse {
        status: 403,
        headers: BTreeMap::new(),
        body: problem.into(),
    }));
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(replies),
    });
    let client = Client::new(endpoint("/api/v1/"), fixture.clone());
    client.get_session().await.unwrap();
    let key = "stable-access-intent-key";
    let revision = "access:revision";
    macro_rules! denied {
        ($call:expr) => {
            assert_eq!($call.await.unwrap_err().code(), "forbidden")
        };
    }
    denied!(client.list_identities(Some("next / ü")));
    denied!(client.get_identity("12"));
    denied!(client.create_identity(
        key,
        &dto::CreateIdentityRequest {
            user_name: "researcher".into(),
            display_name: "Researcher".into(),
            provider_id: "institution".into(),
            provider_subject: "subject".into(),
            email: Presence::Missing
        }
    ));
    denied!(client.update_identity(
        "12",
        key,
        revision,
        &dto::UpdateIdentityRequest {
            display_name: Presence::Missing,
            active: Presence::Present(false),
            email: Presence::Present(Nullable::Null)
        }
    ));
    denied!(client.delete_identity("12", key, revision));
    denied!(client.list_groups(None));
    denied!(client.get_group("GROUP/ü"));
    denied!(client.create_group(
        key,
        &dto::GroupRequest {
            code: "TEAM".into(),
            description: Presence::Missing
        }
    ));
    denied!(client.update_group(
        "GROUP/ü",
        key,
        revision,
        &dto::GroupPatch {
            description: "Updated".into()
        }
    ));
    denied!(client.delete_group("GROUP/ü", key, revision));
    denied!(client.list_memberships("GROUP/ü", None));
    denied!(client.create_membership(
        "GROUP/ü",
        key,
        &dto::CreateMembershipRequest {
            identity_id: dto::Id("12".into())
        }
    ));
    denied!(client.delete_membership("14:12", key, revision));
    denied!(client.list_roles(None));
    denied!(client.list_grants(None, Some("12")));
    denied!(client.create_grant(
        key,
        &dto::CreateGrantRequest {
            subject: dto::Subject {
                kind: dto::SubjectKind::Identity,
                id: dto::Id("12".into())
            },
            role: "OBSERVER".into(),
            scope: dto::AccessScope::Space {
                entity_id: dto::Id("SPACE".into())
            }
        }
    ));
    denied!(client.delete_grant("19", key, revision));
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 18);
    for request in &requests[1..] {
        if request.method == "GET" {
            assert!(!request.headers.contains_key("idempotency-key"));
            continue;
        }
        assert_eq!(request.headers["idempotency-key"], key);
        assert_eq!(request.headers["x-csrf-token"], "csrf");
        if matches!(request.method, "PATCH" | "DELETE") {
            assert_eq!(request.headers["if-match"], "\"access:revision\"");
        } else {
            assert!(!request.headers.contains_key("if-match"));
        }
        if request.method == "DELETE" {
            assert!(request.body.is_none());
        }
    }
    assert!(
        requests[1]
            .url
            .ends_with("identities?limit=25&cursor=next+%2F+%C3%BC")
    );
    assert!(requests[7].url.ends_with("groups/GROUP%2F%C3%BC"));
    assert!(
        requests[11]
            .url
            .ends_with("groups/GROUP%2F%C3%BC/memberships?limit=25")
    );
    assert!(requests[15].url.ends_with("grants?limit=25&subject_id=12"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(requests[4].body.as_deref().unwrap()).unwrap(),
        serde_json::json!({"active":false,"email":null})
    );
}
