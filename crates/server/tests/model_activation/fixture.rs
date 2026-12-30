#[path = "../../../../tests/support/review.rs"]
pub mod source_fixture;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    model_inspection::{ModelInspector, revision_in},
    model_projection::SourceSemantics,
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    coordinator::{Coordinator, CoordinatorLimits, CoordinatorObserver},
    operation::{OperationLimits, OperationRequest, RequestIdentity},
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use openmis_domain::{
    catalog::CatalogRelease,
    metadata::{
        bundle::*,
        semantic_validation::{BundleEnvironment, ResolvedDependency},
    },
    proposal::{CandidateIdentity, ReviewDecision},
};
use openmis_server::{
    review::{
        authority::{AuthorityRegistry, ReviewAuthority, ReviewMode},
        verifier::{ReviewError, SourceDecision, SourceReviewer, Verifier},
    },
    services::{
        model_apply::{ModelApplyServices, ModelApplySettings},
        model_preview::{ModelPreviewServices, RegisteredModelPolicy},
    },
};
use serde_json::{Value, json};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
pub const BUDGET: usize = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct Source {
    pub calls: Arc<AtomicUsize>,
    pub reject_at: Arc<AtomicUsize>,
    pub candidate: Arc<Mutex<Option<CandidateIdentity>>>,
}
impl SourceReviewer for Source {
    async fn check(
        &self,
        a: &ReviewAuthority,
        c: &CandidateIdentity,
        _uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        assert!(a.fixture_only);
        assert_eq!(self.candidate.lock().unwrap().as_ref(), Some(c));
        let count = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let at = self.reject_at.load(Ordering::SeqCst);
        if at > 0 && count >= at {
            return Err(ReviewError::Unavailable);
        }
        Ok(SourceDecision {
            reviewer_id: "controlled-fixture-maintainer".into(),
            decision: ReviewDecision::Approved,
        })
    }
}
pub struct Evidence(ModelBundle);
impl BundleEnvironment for Evidence {
    fn native_namespace(&self, n: &str) -> Option<String> {
        (n == "openbis").then(|| n.into())
    }
    fn supports_capability(&self, c: &str) -> bool {
        c == "openmis.model/base/1"
    }
    fn verifies_behavior(&self, _b: &BehaviorReference) -> bool {
        false
    }
    fn verifies_inventory(&self, b: &ModelBundle) -> bool {
        b.inventory == self.0.inventory
    }
    fn dependency(&self, _d: &Dependency) -> Option<ResolvedDependency<'_>> {
        None
    }
    fn native_reference(
        &self,
        _k: openmis_domain::metadata::semantic_validation::DefinitionKind,
        _r: &DefinitionRef,
    ) -> bool {
        false
    }
    fn supports_definition(
        &self,
        _k: openmis_domain::metadata::semantic_validation::DefinitionKind,
        _v: &Value,
    ) -> bool {
        true
    }
}
pub type Apply = ModelApplyServices<RegisteredModelPolicy<Evidence>, Source>;
pub struct Fixture {
    pub store: ControlStore,
    pub admin: PgPool,
    pub native: PgPool,
    pub access: AccessDirectory,
    pub publication: Publication,
    pub actor: String,
    pub observer: String,
    pub baseline: CatalogRelease,
    pub bundle: ModelBundle,
    pub source: Source,
    pub authority: ReviewAuthority,
    native_url: String,
    native_database: String,
    system: String,
}
fn file(path: &PathBuf) -> String {
    assert!(path.is_absolute());
    fs::read_to_string(path).unwrap()
}
async fn pool(text: &str) -> PgPool {
    let options: PgConnectOptions = text.parse().unwrap();
    PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
pub async fn fixture() -> Fixture {
    let path = PathBuf::from(
        std::env::var_os("OPENMIS_MODEL_WRITE_FIXTURE")
            .expect("Explicit isolated native fixture required"),
    );
    let manifest: Value = serde_json::from_str(&file(&path)).unwrap();
    assert_eq!(manifest["state"], "ready");
    assert_eq!(manifest["fixture_only"], true);
    assert_eq!(manifest["coordinator_ready"], true);
    assert_eq!(manifest["native_database"], "openmis_model_native");
    assert_eq!(manifest["native_owner"], "model_owner");
    let admin_url = file(&PathBuf::from(manifest["admin_url_file"].as_str().unwrap()));
    let provisioning = pool(admin_url.trim()).await;
    let unique: String = sqlx::query_scalar("SELECT replace(gen_random_uuid()::text,'-','')")
        .fetch_one(&provisioning)
        .await
        .unwrap();
    let control_database = format!("model_control_{unique}");
    let native_database = format!("model_native_{unique}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE {control_database} OWNER fixture_migrator"
    )))
    .execute(&provisioning)
    .await
    .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE {native_database} TEMPLATE openmis_model_native OWNER model_owner"
    )))
    .execute(&provisioning)
    .await
    .unwrap();
    let settings =
        file(&PathBuf::from(manifest["root"].as_str().unwrap()).join("private/test.env"));
    let settings: BTreeMap<_, _> = settings
        .lines()
        .map(|line| {
            line.split_once('=')
                .expect("Fixture configuration assignment")
        })
        .collect();
    let config = |prefix: &str| {
        let mut endpoint = url::Url::parse(
            settings
                .get(format!("OPENMIS_{prefix}_URL").as_str())
                .unwrap(),
        )
        .unwrap();
        endpoint.set_path(&control_database);
        let role = settings
            .get(format!("OPENMIS_{prefix}_ROLE").as_str())
            .unwrap()
            .to_string();
        (
            DatabaseConfig::new(endpoint.to_string(), control_database.clone(), role, 8).unwrap(),
            endpoint.to_string(),
        )
    };
    let (migration, admin_url) = config("CONTROL_MIGRATION_TEST");
    let (runtime, _) = config("CONTROL_RUNTIME_TEST");
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            &format!("model-activation-{unique}"),
            json!({"control_only_test":true}),
        )
        .await
        .unwrap();
    let admin = pool(&admin_url).await;
    sqlx::query("UPDATE openmis_control.installation SET active_family='openmis',mode='enabled',epoch=1 WHERE singleton").execute(&admin).await.unwrap();
    let mut native_url = url::Url::parse(
        file(&PathBuf::from(
            manifest["native_url_file"].as_str().unwrap(),
        ))
        .trim(),
    )
    .unwrap();
    native_url.set_path(&native_database);
    let native_url = native_url.to_string();
    let native = pool(&native_url).await;
    let system: String =
        sqlx::query_scalar("SELECT system_identifier::text FROM pg_control_system()")
            .fetch_one(&native)
            .await
            .unwrap();
    let access = AccessDirectory::new(native.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let observer = access
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 64,
            max_response_bytes: BUDGET,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(30),
        },
    )
    .unwrap();
    let (manifest, baseline, document) = source_fixture::catalog::fixture();
    store
        .install_supplied_catalog(&manifest, &[(&baseline, &document)])
        .await
        .unwrap();
    let (_, _, authority) = source_fixture::fixture_proposal();
    provisioning.close().await;
    Fixture {
        store,
        admin,
        native,
        access,
        publication,
        actor,
        observer,
        baseline,
        bundle: serde_json::from_str(&document).unwrap(),
        source: Source::default(),
        authority,
        native_url,
        native_database,
        system,
    }
}
impl Fixture {
    pub fn proposals(
        &self,
    ) -> openmis_server::services::proposals::ProposalServices<
        openmis_server::services::proposals::NativeProposalAccess,
    > {
        use openmis_server::services::proposals::{NativeProposalAccess, ProposalServices};
        ProposalServices::new(
            self.store.clone(),
            NativeProposalAccess::new(self.store.clone(), self.access.clone()),
            Duration::from_secs(30),
            2,
        )
        .unwrap()
    }
    pub async fn approved_proposal(&self) -> openmis_domain::proposal::Proposal {
        let mut bundle = self.bundle.clone();
        bundle.definitions.property_definitions[0].label.default = "Reviewed quality score".into();
        let request=self.request("create_schema_proposal","schema-proposals",None,json!({"title":"Synthetic reviewed quality metadata","rationale":"Exercise exact source approval in the isolated fixture","base_schema_release_ids":[self.baseline.id()],"candidate_bundle":bundle})).await;
        let services = self.proposals();
        let receipt = services
            .submit(request, chrono::Utc::now().timestamp())
            .await
            .unwrap();
        let id = receipt.result_identity.as_ref().unwrap()["id"]
            .as_str()
            .unwrap();
        let p = self.store.proposal_record(id, None).await.unwrap();
        *self.source.candidate.lock().unwrap() = Some(p.candidate.clone());
        let request=self.request("check_schema_proposal_review",&p.id,Some(&p.revision),json!({"candidate_revision":p.candidate.revision,"evidence_uris":[format!("{}/pull/3#pullrequestreview-7",self.authority.repository)]})).await;
        services
            .check_reviews(request, &self.verifier(), chrono::Utc::now().timestamp())
            .await
            .unwrap();
        let p = self.store.proposal_record(id, None).await.unwrap();
        assert_eq!(p.state, openmis_domain::proposal::ProposalState::Approved);
        p
    }
    pub fn verifier(&self) -> Verifier<Source> {
        Verifier::new(
            AuthorityRegistry::new(vec![self.authority.clone()], ReviewMode::Fixture).unwrap(),
            self.source.clone(),
        )
    }
    pub fn policy(&self) -> RegisteredModelPolicy<Evidence> {
        RegisteredModelPolicy::new(
            Evidence(self.bundle.clone()),
            BTreeMap::from([(
                self.baseline.source_repository().into(),
                SourceSemantics::NativeDeclarations,
            )]),
        )
        .unwrap()
    }
    pub fn inspector(&self) -> ModelInspector<Publication> {
        ModelInspector::new(
            self.native.clone(),
            self.access.clone(),
            self.publication.clone(),
            BUDGET,
            Duration::from_secs(30),
        )
        .unwrap()
    }
    pub fn services(&self) -> Apply {
        ModelApplyServices::new(
            self.store.clone(),
            self.native.clone(),
            self.access.clone(),
            self.publication.clone(),
            self.policy(),
            self.verifier(),
            ModelApplySettings {
                main_resource: "model-native".into(),
                max_native_bytes: BUDGET,
                deadline: Duration::from_secs(60),
                max_concurrent: 2,
            },
        )
        .unwrap()
    }
    pub async fn coordinator(
        &self,
        observer: Option<Arc<dyn CoordinatorObserver>>,
    ) -> Arc<Coordinator> {
        let pg = PgInventory::connect(vec![self.native_participant()])
            .await
            .unwrap();
        Arc::new(
            Coordinator::open(
                self.store.clone(),
                1,
                pg,
                StorageInventory::open(self.store.clone(), vec![], None)
                    .await
                    .unwrap(),
                CoordinatorLimits {
                    operations: OperationLimits {
                        max_pending: 64,
                        max_request_bytes: 16 * 1024,
                        max_targets: 65536,
                    },
                    max_active: 2,
                    max_result_bytes: 4 * 1024 * 1024,
                },
                observer,
            )
            .await
            .unwrap(),
        )
    }
    pub fn native_participant(&self) -> PgParticipantSettings {
        PgParticipantSettings {
            resource: "model-native".into(),
            database_url: self.native_url.clone(),
            database: self.native_database.clone(),
            role: "model_writer".into(),
            system_identifier: self.system.clone(),
            prepare_budget: 32,
            max_connections: 4,
            statement_timeout_seconds: 30,
        }
    }
    pub async fn revision(&self) -> String {
        let mut tx = self.native.begin().await.unwrap();
        let revision = revision_in(&mut tx, BUDGET).await.unwrap();
        tx.rollback().await.unwrap();
        revision
    }
    pub async fn preview(&self, source: Value) -> dto::ModelPreview {
        let service = ModelPreviewServices::new(
            self.store.clone(),
            self.inspector(),
            self.policy(),
            self.verifier(),
            Duration::from_secs(300),
            Duration::from_secs(60),
            2,
        )
        .unwrap();
        let request = self
            .request(
                "preview_model",
                "model-previews",
                None,
                json!({"source":source,"expected_model_revision":self.revision().await}),
            )
            .await;
        let receipt = service.submit(request).await.unwrap();
        let dto::OperationResult::ModelPreview { value } =
            dto::OperationResult::from_json(receipt.result_body.as_ref().unwrap()).unwrap()
        else {
            panic!("Expected preview")
        };
        *value
    }
    pub async fn request(
        &self,
        kind: &str,
        target: &str,
        revision: Option<&str>,
        payload: Value,
    ) -> OperationRequest {
        let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
            .fetch_one(&self.native)
            .await
            .unwrap();
        OperationRequest {
            principal: self.actor.clone(),
            idempotency_key: id,
            identity: RequestIdentity {
                operation_id: kind.into(),
                target: target.into(),
                preconditions: revision
                    .map(|r| BTreeMap::from([(target.into(), r.into())]))
                    .unwrap_or_default(),
                payload,
            },
        }
    }
    pub async fn application(&self, p: &dto::ModelPreview) -> OperationRequest {
        self.request("apply_model_preview",&p.id.0,Some(&p.revision.0),json!({"expected_model_revision":p.current_model_revision,"bundle_revision":p.bundle_revision})).await
    }
    pub async fn close(self) {
        self.native.close().await;
        self.admin.close().await;
        self.store.close().await;
    }
}
