//! Real sessions, canonical workspace grants and durable process HTTP receipts.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture includes activation services."
)]
mod fixture;
use axum::{Router, http::StatusCode};
use fixture::*;
use openmis_compatibility::openbis_7_0::records::ReadSettings;
use openmis_domain::{authorization::Action, process::Workspace};
use openmis_server::services::processes::{Error, NativeProcessAccess, ProcessAccess};
use openmis_server::{
    auth::sessions::random_secret,
    http::{ServiceState, app},
    services::processes::ProcessServices,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
#[path = "model_http/support.rs"]
#[allow(
    dead_code,
    reason = "Shared HTTP setup also supports activation route tests."
)]
mod support;
use support::send;
#[path = "process_http/bounds.rs"]
mod bounds;
#[path = "process_http/reads.rs"]
mod reads;
#[path = "process_http/writes.rs"]
mod writes;
async fn http(f: &Fixture) -> (Router, String, String, support::oidc_fixture::Fixture) {
    let (mut state, _queue, admin, observer, provider) = support::state(f).await;
    ServiceState::attach_processes(
        &mut state,
        Arc::new(
            ProcessServices::with_previews(
                f.store.clone(),
                access(f),
                Arc::new(f.proposals()),
                Duration::from_secs(30),
                4,
            )
            .unwrap(),
        ),
    )
    .unwrap();
    (app(state), admin, observer, provider)
}
async fn spaces(f: &Fixture) -> Vec<(i64, String)> {
    let rows = sqlx::query_as("SELECT id,code FROM spaces ORDER BY id LIMIT 2")
        .fetch_all(&f.native)
        .await
        .unwrap();
    assert!(rows.len() == 2);
    rows
}
fn draft(f: &Fixture, space: &str) -> Value {
    json!({"name":"Specimen quality","purpose":"Review measured specimens","workspace":{"kind":"spaces","id":space},"schema_release_ids":[f.baseline.id()],"proposal_ids":[],"steps":[{"id":"receive","title":"Receive","instructions":"Measure","responsible_roles":["technician"],"inputs":[],"outputs":[{"schema_release_id":f.baseline.id(),"kind":"objects","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]}]})
}
async fn create(http: &Router, token: &str, draft: &Value) -> Value {
    let (status, _, receipt) = send(
        http,
        token,
        "POST",
        "/api/v1/processes",
        Some(draft),
        &[("idempotency-key", &random_secret())],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{receipt}");
    receipt
}

fn access(f: &Fixture) -> NativeProcessAccess {
    NativeProcessAccess::new(
        f.native.clone(),
        f.access.clone(),
        f.publication.clone(),
        ReadSettings {
            max_page_size: 200,
            max_scan: 8192,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap()
}
async fn scoped_role(f: &Fixture, role: &str, space: i64, project: Option<i64>) {
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id::text=$1")
        .bind(&f.observer)
        .execute(&f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee::text=$1")
        .bind(&f.observer)
        .execute(&f.native)
        .await
        .unwrap();
    assert_eq!(sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,project_id,pers_id_grantee,pers_id_registerer) VALUES(nextval('role_assignment_id_seq'),$2,$3,$4,$1,$5)")
        .bind(f.observer.parse::<i64>().unwrap()).bind(role).bind(project.is_none().then_some(space)).bind(project).bind(f.actor.parse::<i64>().unwrap())
        .execute(&f.native).await.unwrap().rows_affected(),1);
}
#[tokio::test]
async fn native_process_access_uses_canonical_scopes_for_space_and_project_grants() {
    let f = fixture().await;
    let (space,code,project,perm_id):(i64,String,i64,String)=sqlx::query_as("SELECT s.id,s.code,p.id,p.perm_id FROM spaces s JOIN projects p ON p.space_id=s.id ORDER BY p.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    let spaces = Workspace {
        kind: "spaces".into(),
        id: code,
    };
    let projects = Workspace {
        kind: "projects".into(),
        id: perm_id,
    };
    scoped_role(&f, "USER", space, None).await;
    let service = access(&f);
    assert_eq!(
        service
            .authorize(&f.observer, &spaces, Action::Write, 0)
            .await,
        Ok(())
    );
    assert_eq!(
        service
            .authorize(&f.observer, &projects, Action::Write, 0)
            .await,
        Ok(())
    );
    scoped_role(&f, "USER", space, Some(project)).await;
    assert_eq!(
        service
            .authorize(&f.observer, &projects, Action::Write, 0)
            .await,
        Ok(())
    );
    assert!(matches!(
        service
            .authorize(&f.observer, &spaces, Action::Write, 0)
            .await,
        Err(Error::NotFound | Error::Forbidden)
    ));
    scoped_role(&f, "OBSERVER", space, Some(project)).await;
    assert_eq!(
        service
            .authorize(&f.observer, &projects, Action::Read, 0)
            .await,
        Ok(())
    );
    assert_eq!(
        service
            .authorize(&f.observer, &projects, Action::Write, 0)
            .await,
        Err(Error::Forbidden)
    );
    f.close().await;
}
