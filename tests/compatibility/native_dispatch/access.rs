use super::*;
use openmis_compatibility::openbis_7_0::{
    access_mutations::AccessKind,
    access_records::{AccessBrowse, AccessQuery, AccessReadError, AccessReader},
};
use openmis_server::{
    auth::{providers::IdentityBinding, settings::AuthConfig},
    services::access_mutations::{AccessDispatcher, AccessMutationServices},
};

fn target(kind: &str, id: &str) -> String {
    format!("access:{kind}:{}:{id}", id.len())
}
async fn success(h: &support::Harness, d: &AccessDispatcher, request: OperationRequest) -> Value {
    let Submission::Job(job) = h.queue.submit(request.clone()).await.unwrap() else {
        panic!("Fresh access job required")
    };
    let claim = Arc::new(
        h.queue
            .claim(1, "access-dispatch-test", d.kinds())
            .await
            .unwrap()
            .unwrap(),
    );
    assert_eq!(claim.id(), job.id);
    assert!(matches!(
        d.dispatch(h.queue.clone(), claim.clone()).await.unwrap(),
        DispatchOutcome::Completed
    ));
    h.queue.finish(&claim).await.unwrap();
    let record = h
        .store
        .operation_for(&h.actor, &job.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, OperationState::Completed);
    let Submission::ExistingOperation(replay) = h.queue.submit(request).await.unwrap() else {
        panic!("Access replay must retain receipt")
    };
    assert_eq!(record.result_body, replay.result_body);
    let body = record.result_body.unwrap();
    dto::OperationResult::from_json(&body).unwrap();
    serde_json::from_str(&body).unwrap()
}
async fn remove(h: &support::Harness, d: &AccessDispatcher, kind: &str, record: &Value) {
    let value = &record["value"];
    let id = value["id"].as_str().unwrap();
    let result = success(
        h,
        d,
        h.request(
            &format!("access-delete-{kind}"),
            &format!("delete_{kind}"),
            &target(kind, id),
            json!({}),
            Some(value["revision"].as_str().unwrap()),
        ),
    )
    .await;
    assert_eq!(
        result,
        json!({"kind":"deletion","value":{"target_type":kind,"target_id":id,"purged":true}})
    );
}
pub async fn run(
    h: &support::Harness,
    coordinator: Arc<Coordinator>,
    services: NativeServices,
    native: &sqlx::PgPool,
    publication: &Publication,
) {
    let reader = AccessReader::new(
        native.clone(),
        AccessDirectory::new(native.clone(), true),
        publication.clone(),
        ReadSettings {
            max_page_size: 200,
            max_scan: 8192,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let observer = h
        .access
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    assert!(
        reader
            .detail(&observer, 0, AccessKind::Identity, &h.actor)
            .await
            .is_ok(),
        "Native scoped observers can inspect person profiles"
    );
    assert!(matches!(
        reader
            .list(
                &observer,
                0,
                AccessQuery {
                    kind: AccessKind::Group,
                    group_id: None,
                    subject_id: None
                },
                AccessBrowse {
                    limit: 50,
                    after: None
                }
            )
            .await,
        Err(AccessReadError::Forbidden)
    ));
    let username = format!("access_worker_{}", h.key);
    // This fixture injects an already configured external-subject binding; no
    // provider handshake is being represented as tested by these native writes.
    let configuration = AuthConfig {
        origin: "https://example.test".into(),
        session_ttl_seconds: 3600,
        limits: openmis_coordination::sessions::AuthLimits {
            max_sessions: 100,
            max_sessions_per_identity: 10,
            max_challenges: 10,
        },
        project_authorization: true,
        providers: vec![],
        bindings: vec![IdentityBinding {
            provider_id: "fixture".into(),
            subject: username.clone(),
            native_user_name: username.clone(),
        }],
        secret_sources: vec![],
    };
    let dispatcher = AccessDispatcher::new(
        coordinator.clone(),
        AccessMutationServices::new(services.clone(), &configuration),
    );
    assert_eq!(dispatcher.kinds().len(), 10);
    let person=success(h,&dispatcher,h.request("access-person","create_identity","access:identities",json!({"user_name":username,"display_name":"Researcher 名","provider_id":"fixture","provider_subject":username,"email":"native@example.test"}),None)).await;
    assert_eq!(person["kind"], "identity");
    assert_eq!(person["value"]["provider_subject"], username);
    let id = person["value"]["id"].as_str().unwrap();
    let grants: i64 =
        sqlx::query_scalar("SELECT count(*) FROM role_assignments WHERE pers_id_grantee::text=$1")
            .bind(id)
            .fetch_one(native)
            .await
            .unwrap();
    assert_eq!(grants, 0);
    let updated_person = success(
        h,
        &dispatcher,
        h.request(
            "access-person-update",
            "update_identity",
            &target("identity", id),
            json!({"display_name":"Updated researcher","email":null,"active":false}),
            Some(person["value"]["revision"].as_str().unwrap()),
        ),
    )
    .await;
    let code = format!("ACCESS_WORKER_{}", h.key);
    let group = success(
        h,
        &dispatcher,
        h.request(
            "access-group",
            "create_group",
            "access:groups",
            json!({"code":code,"description":"created"}),
            None,
        ),
    )
    .await;
    let group = success(
        h,
        &dispatcher,
        h.request(
            "access-group-update",
            "update_group",
            &target("group", &code),
            json!({"description":"updated"}),
            Some(group["value"]["revision"].as_str().unwrap()),
        ),
    )
    .await;
    let membership = success(
        h,
        &dispatcher,
        h.request(
            "access-membership",
            "create_membership",
            &target("group", &code),
            json!({"identity_id":id}),
            None,
        ),
    )
    .await;
    let grant=success(h,&dispatcher,h.request("access-grant","create_grant","access:grants",json!({"subject":{"kind":"group","id":code},"role":"OBSERVER","scope":{"kind":"instance"}}),None)).await;
    let members = reader
        .list(
            &h.actor,
            0,
            AccessQuery {
                kind: AccessKind::Membership,
                group_id: Some(code.clone()),
                subject_id: None,
            },
            AccessBrowse {
                limit: 1,
                after: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(members.items.len(), 1);
    assert_eq!(members.items[0].value, membership["value"]);
    let grants = reader
        .list(
            &h.actor,
            0,
            AccessQuery {
                kind: AccessKind::Grant,
                group_id: None,
                subject_id: Some(code.clone()),
            },
            AccessBrowse {
                limit: 1,
                after: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(grants.items.len(), 1);
    assert_eq!(grants.items[0].value, grant["value"]);
    let people_query = AccessQuery {
        kind: AccessKind::Identity,
        group_id: None,
        subject_id: None,
    };
    let first = reader
        .list(
            &h.actor,
            0,
            people_query.clone(),
            AccessBrowse {
                limit: 1,
                after: None,
            },
        )
        .await
        .unwrap();
    assert!(first.next.is_some());
    let second = reader
        .list(
            &h.actor,
            0,
            people_query.clone(),
            AccessBrowse {
                limit: 1,
                after: first.next.clone(),
            },
        )
        .await
        .unwrap();
    assert_ne!(first.items[0].id, second.items[0].id);
    remove(h, &dispatcher, "membership", &membership).await;
    assert!(
        matches!(
            reader
                .list(
                    &h.actor,
                    0,
                    people_query,
                    AccessBrowse {
                        limit: 1,
                        after: first.next
                    }
                )
                .await,
            Err(AccessReadError::StaleCursor)
        ),
        "Access changes invalidate stale directory continuations"
    );
    use openmis_compatibility::openbis_7_0::{
        access_mutations::AccessCommand, mutations::MutationError,
    };
    assert!(matches!(
        reader
            .admit(
                &observer,
                0,
                &AccessCommand::CreateGroup {
                    code: "DENIED".into(),
                    description: None
                }
            )
            .await,
        Err(MutationError::Forbidden)
    ));
    reader
        .admit(
            &h.actor,
            0,
            &AccessCommand::CreateGroup {
                code: "ALLOWED".into(),
                description: None,
            },
        )
        .await
        .unwrap();
    remove(h, &dispatcher, "grant", &grant).await;
    remove(h, &dispatcher, "group", &group).await;
    remove(h, &dispatcher, "identity", &updated_person).await;
    let events:i64=sqlx::query_scalar("SELECT count(*) FROM events WHERE entity_type='AUTHORIZATION_GROUP' AND identifiers=$1 AND pers_id_registerer::text=$2").bind(code).bind(&h.actor).fetch_one(native).await.unwrap();
    assert_eq!(events, 1);
    super::access_http::run(h, coordinator, services, native, publication).await;
}
