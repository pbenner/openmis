use super::*;
use openmis_contracts::dto;
use openmis_coordination::operation::{OperationRecord, OperationRequest};
use openmis_server::services::{
    proposals::{Error, ProposalApi, ProposalView},
    records::PageRequest,
};
use std::{future::Future, pin::Pin, sync::atomic::AtomicBool};
type ApiFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;
struct Demote {
    inner: Arc<dyn ProposalApi>,
    native: sqlx::PgPool,
    actor: String,
    armed: Arc<AtomicBool>,
}
impl ProposalApi for Demote {
    fn list<'a>(
        &'a self,
        actor: &'a str,
        page: PageRequest,
        now: i64,
    ) -> ApiFuture<'a, ProposalView> {
        self.inner.list(actor, page, now)
    }
    fn get<'a>(
        &'a self,
        actor: &'a str,
        id: &'a str,
        revision: Option<&'a str>,
        now: i64,
    ) -> ApiFuture<'a, ProposalView> {
        self.inner.get(actor, id, revision, now)
    }
    fn export<'a>(&'a self, actor: &'a str, id: &'a str, now: i64) -> ApiFuture<'a, ProposalView> {
        self.inner.export(actor, id, now)
    }
    fn submit(&self, request: OperationRequest, now: i64) -> ApiFuture<'_, OperationRecord> {
        self.inner.submit(request, now)
    }
    fn receipt_visible<'a>(
        &'a self,
        actor: &'a str,
        record: &'a OperationRecord,
        now: i64,
    ) -> ApiFuture<'a, bool> {
        Box::pin(async move {
            let visible = self.inner.receipt_visible(actor, record, now).await?;
            if self.armed.swap(false, Ordering::SeqCst) {
                sqlx::query(
                    "UPDATE role_assignments SET role_code='OBSERVER' WHERE pers_id_grantee::text=$1",
                )
                .bind(&self.actor)
                .execute(&self.native)
                .await
                .unwrap();
            }
            Ok(visible)
        })
    }
}
#[tokio::test]
async fn administrator_demotion_during_receipt_encoding_revokes_access_to_another_authors_operation()
 {
    let f = fixture().await;
    sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,pers_id_grantee,pers_id_registerer) SELECT nextval('role_assignment_id_seq'),'USER',min(id),$1,$2 FROM spaces")
        .bind(f.observer.parse::<i64>().unwrap()).bind(f.actor.parse::<i64>().unwrap()).execute(&f.native).await.unwrap();
    let (mut state, _queue, admin, observer, _provider) = support::state(&f).await;
    let armed = Arc::new(AtomicBool::new(false));
    let api = ProposalHttpServices::new(Arc::new(f.proposals()), f.verifier(), 2).unwrap();
    ServiceState::attach_proposals(
        &mut state,
        Arc::new(Demote {
            inner: Arc::new(api),
            native: f.native.clone(),
            actor: f.actor.clone(),
            armed: armed.clone(),
        }),
    )
    .unwrap();
    let http = app(state);
    let created = create(&http, &observer, &draft(&f)).await;
    let location = format!("/api/v1/operations/{}", created["id"].as_str().unwrap());
    assert_eq!(
        send(&http, &admin, "GET", &location, None, &[]).await.0,
        StatusCode::OK
    );
    armed.store(true, Ordering::SeqCst);
    assert_eq!(
        send(&http, &admin, "GET", &location, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&http, &observer, "GET", &location, None, &[]).await.0,
        StatusCode::OK
    );
    // The demoted user still has definition-read access; receipt-owner scope is
    // an independent check and cannot be inferred from that permission.
    let path = format!(
        "/api/v1/schema-proposals/{}",
        created["result"]["value"]["id"].as_str().unwrap()
    );
    let (status, _, proposal) = send(&http, &admin, "GET", &path, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let _: dto::SchemaProposal = serde_json::from_value(proposal).unwrap();
    f.close().await;
}

struct ChangeAfterAuthorization {
    access: openmis_server::services::proposals::NativeProposalAccess,
    control: sqlx::PgPool,
    checks: std::sync::atomic::AtomicUsize,
}
impl openmis_server::services::proposals::ProposalAccess for ChangeAfterAuthorization {
    async fn authorize(
        &self,
        actor: &str,
        action: openmis_domain::authorization::Action,
        proposal: Option<&openmis_domain::proposal::Proposal>,
        now: i64,
    ) -> Result<(), Error> {
        self.access.authorize(actor, action, proposal, now).await?;
        if self.checks.fetch_add(1, Ordering::SeqCst) == 2 {
            sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('native:access',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1").execute(&self.control).await.unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn proposal_commit_rechecks_access_and_receipt_permissions_allow_only_their_own_barrier() {
    use openmis_coordination::management::ManagementError;
    use openmis_server::services::proposals::{NativeProposalAccess, ProposalServices};
    let f = fixture().await;
    let service = ProposalServices::new(
        f.store.clone(),
        ChangeAfterAuthorization {
            access: NativeProposalAccess::new(f.store.clone(), f.access.clone()),
            control: f.admin.clone(),
            checks: std::sync::atomic::AtomicUsize::new(0),
        },
        std::time::Duration::from_secs(30),
        2,
    )
    .unwrap();
    let request = f
        .request(
            "create_schema_proposal",
            "schema-proposals",
            None,
            draft(&f),
        )
        .await;
    assert!(matches!(
        service.submit(request.clone(), 0).await,
        Err(Error::Unavailable)
    ));
    assert!(f.store.management_replay(&request).await.unwrap().is_none());
    assert!(
        f.store
            .proposal_heads(None, None, 64)
            .await
            .unwrap()
            .is_empty()
    );
    let receipt = service.submit(request, 0).await.unwrap();
    sqlx::query("INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES('native:access',$1)").bind(&receipt.id).execute(&f.admin).await.unwrap();
    assert_eq!(
        f.store
            .authorize_receipt_access(&receipt.id, || async { Ok(true) })
            .await,
        Ok(true)
    );
    assert_eq!(
        f.store.authorize_management(|| async { Ok(true) }).await,
        Err(ManagementError::Unavailable)
    );
    assert_eq!(
        f.store
            .authorize_receipt_access(&random_secret(), || async { Ok(true) })
            .await,
        Err(ManagementError::Unavailable)
    );
    assert_eq!(f.store.authorize_receipt_access(&receipt.id,||async{
        sqlx::query("UPDATE openmis_control.publication_version SET version=version+1 WHERE resource='native:access'").execute(&f.admin).await.unwrap();Ok(true)
    }).await,Err(ManagementError::Unavailable));
    sqlx::query("DELETE FROM openmis_control.publication_barrier WHERE resource='native:access'")
        .execute(&f.admin)
        .await
        .unwrap();
    f.close().await;
}
