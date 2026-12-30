use super::*;
use openmis_coordination::sessions::{AuthLimits, SessionIssue};
use openmis_server::auth::sessions::token_digest;
use std::sync::atomic::{AtomicUsize, Ordering};

struct ChangedAfterCheck {
    access: NativeProcessAccess,
    control: sqlx::PgPool,
    checks: AtomicUsize,
}
impl ProcessAccess for ChangedAfterCheck {
    async fn authorize(
        &self,
        actor: &str,
        workspace: &Workspace,
        action: Action,
        now: i64,
    ) -> Result<(), Error> {
        self.access.authorize(actor, workspace, action, now).await?;
        if self.checks.fetch_add(1, Ordering::SeqCst) == 1 {
            // Inject publication after the last permission check but before the
            // control transaction acquires its installation lock.
            sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('native:access',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
                .execute(&self.control).await.unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn changed_access_before_commit_leaves_no_process_or_receipt() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    let service = ProcessServices::new(
        f.store.clone(),
        ChangedAfterCheck {
            access: access(&f),
            control: f.admin.clone(),
            checks: AtomicUsize::new(0),
        },
        Duration::from_secs(30),
        2,
    )
    .unwrap();
    let request = f
        .request("create_process", "processes", None, draft(&f, &spaces[0].1))
        .await;
    assert!(matches!(
        service.submit(request.clone(), 0).await,
        Err(Error::Unavailable)
    ));
    assert!(f.store.management_replay(&request).await.unwrap().is_none());
    assert!(
        f.store
            .process_heads(None, None, 64)
            .await
            .unwrap()
            .is_empty()
    );
    // A fresh retry checks permissions against the new publication version.
    assert!(service.submit(request, 0).await.is_ok());
    f.close().await;
}

#[tokio::test]
async fn scanning_hidden_workflows_is_bounded_and_does_not_issue_a_continuation() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    scoped_role(&f, "USER", spaces[0].0, None).await;
    let (http, _admin, steward, _provider) = http(&f).await;
    // Populate valid immutable history in the isolated control fixture. None of
    // these documents should be loaded or returned to the other workspace.
    let draft = draft(&f, &spaces[1].1);
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("INSERT INTO openmis_control.process(installation_id,id,head,workspace_kind,workspace_id) SELECT i.id,gen_random_uuid()::text,1,'spaces',$1 FROM openmis_control.installation i CROSS JOIN generate_series(1,1025) WHERE i.singleton")
        .bind(&spaces[1].1).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.process_revision(installation_id,process_id,number,document) SELECT installation_id,id,1,jsonb_build_object('id',id,'revision','process:'||id||':1','state','draft','published_revision',NULL,'draft',$1::jsonb,'author_id',$2::text,'updated_at_unix_micros',1000000) FROM openmis_control.process")
        .bind(draft).bind(&f.actor).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let (status, _, response) = send(
        &http,
        &steward,
        "GET",
        "/api/v1/processes?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{response}");
    assert_eq!(response["code"], "process_capacity");
    assert!(response.get("page").is_none());
    f.close().await;
}

#[tokio::test]
async fn process_cookie_mutations_require_origin_and_csrf() {
    let f = fixture().await;
    let spaces = spaces(&f).await;
    let (http, _admin, _observer, _provider) = http(&f).await;
    let token = random_secret();
    let csrf = random_secret();
    f.store
        .issue_session(
            SessionIssue {
                id: random_secret(),
                identity_id: f.actor.clone(),
                provider_id: "model-http".into(),
                provider_subject: "admin".into(),
                mode: "cookie".into(),
                token_digest: token_digest(&token),
                csrf_secret: csrf.clone(),
                ttl_seconds: 300,
                identity_expires_at: None,
            },
            AuthLimits {
                max_sessions: 100,
                max_sessions_per_identity: 10,
                max_challenges: 10,
            },
        )
        .await
        .unwrap();
    let cookie = format!("__Host-openmis={token}");
    let key = random_secret();
    let draft = draft(&f, &spaces[0].1);
    let base = [
        ("cookie", cookie.as_str()),
        ("idempotency-key", key.as_str()),
    ];
    assert_eq!(
        send(&http, "", "POST", "/api/v1/processes", Some(&draft), &base)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let mut headers = base.to_vec();
    headers.push(("x-csrf-token", &csrf));
    assert_eq!(
        send(
            &http,
            "",
            "POST",
            "/api/v1/processes",
            Some(&draft),
            &headers
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    headers.push(("origin", "https://research.example"));
    let (status, _, receipt) = send(
        &http,
        "",
        "POST",
        "/api/v1/processes",
        Some(&draft),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    f.close().await;
}
