//! Durable preview service with PostgreSQL control state and explicit native /
//! authority test ports. Real native observations have their own adapter suite.
#[path = "../../../tests/support/review.rs"]
mod fixture;
use openmis_compatibility::openbis_7_0::model_projection::SourceSemantics;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    operation::{OperationRequest, RequestIdentity},
};
use openmis_domain::metadata::{
    bundle::*,
    preview::*,
    semantic_validation::{BundleEnvironment, ResolvedDependency},
};
use openmis_server::{
    review::{
        authority::{AuthorityRegistry, ReviewAuthority, ReviewMode},
        verifier::{ReviewError, SourceDecision, SourceReviewer, Verifier},
    },
    services::model_preview::{Error, ModelAccess, ModelPreviewServices, RegisteredModelPolicy},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Native(Arc<AtomicU8>);
impl ModelAccess for Native {
    async fn authorize(&self, actor: &str) -> Result<(), Error> {
        if actor != "administrator" || self.0.load(Ordering::SeqCst) == 9 {
            return Err(Error::NotFound);
        }
        Ok(())
    }
    async fn inspect(
        &self,
        _actor: &str,
        desired: &[TargetDefinition],
        managed: &[DefinitionKey],
    ) -> Result<NativeState, Error> {
        assert!(managed.is_empty());
        let mode = self.0.load(Ordering::SeqCst);
        Ok(NativeState {
            revision: "native-model:fixture-revision".into(),
            observations: desired
                .iter()
                .map(|d| Observation {
                    key: d.key.clone(),
                    current: (mode == 1).then(|| d.clone()),
                    records: if mode == 2 { 3 } else { 0 },
                    values_present: 0,
                    missing_required: if mode == 2 { 3 } else { 0 },
                    invalid_values: 0,
                    dependent_references: 0,
                    validation_complete: true,
                    blockers: vec![],
                })
                .collect(),
        })
    }
}
struct Offline;
impl SourceReviewer for Offline {
    async fn check(
        &self,
        _a: &ReviewAuthority,
        _c: &openmis_domain::proposal::CandidateIdentity,
        _uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        Err(ReviewError::Unavailable)
    }
}
struct Evidence(ModelBundle);
impl BundleEnvironment for Evidence {
    fn native_namespace(&self, namespace: &str) -> Option<String> {
        (namespace == "openbis").then(|| namespace.into())
    }
    fn supports_capability(&self, capability: &str) -> bool {
        capability == "openmis.model/base/1"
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
        _d: &Value,
    ) -> bool {
        true
    }
}
fn config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Isolated governance control fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
fn request(source: Value, revision: &str) -> OperationRequest {
    OperationRequest {
        principal: "administrator".into(),
        idempotency_key: format!(
            "preview-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
        identity: RequestIdentity {
            operation_id: "preview_model".into(),
            target: "model-previews".into(),
            preconditions: BTreeMap::new(),
            payload: json!({"source":source,"expected_model_revision":revision}),
        },
    }
}
fn value(receipt: &openmis_coordination::operation::OperationRecord) -> dto::ModelPreview {
    let result = dto::OperationResult::from_json(receipt.result_body.as_ref().unwrap()).unwrap();
    let dto::OperationResult::ModelPreview { value } = result else {
        panic!("Expected preview receipt")
    };
    *value
}
#[tokio::test]
async fn approved_baselines_preview_durably_with_retries_expiry_denials_and_native_impact() {
    let runtime = config("CONTROL_RUNTIME_TEST");
    initialize(&config("CONTROL_MIGRATION_TEST"), runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime.clone()).await.unwrap();
    store
        .register_installation("catalog-store-fixture", json!({"control_only_test":true}))
        .await
        .unwrap();
    let (manifest, release, document) = fixture::catalog::fixture();
    store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let before = store.installation().await.unwrap().unwrap();
    let (_, _, authority) = fixture::fixture_proposal();
    let mode = Arc::new(AtomicU8::new(0));
    let policy = RegisteredModelPolicy::new(
        Evidence(openmis_server::model_bundle::parse(&document).unwrap()),
        BTreeMap::from([(
            release.source_repository().into(),
            SourceSemantics::NativeDeclarations,
        )]),
    )
    .unwrap();
    let service = ModelPreviewServices::new(
        store.clone(),
        Native(mode.clone()),
        policy,
        Verifier::new(
            AuthorityRegistry::new(vec![authority], ReviewMode::Fixture).unwrap(),
            Offline,
        ),
        Duration::from_secs(2),
        Duration::from_secs(30),
        2,
    )
    .unwrap();
    let source = json!({"kind":"catalog_release","schema_release_id":release.id()});
    let create = request(source.clone(), "native-model:fixture-revision");
    let receipt = service.submit(create.clone()).await.unwrap();
    let first = value(&receipt);
    assert!(first.can_apply);
    assert_eq!(first.changes.len(), 8);
    assert!(
        first
            .changes
            .iter()
            .all(|c| c.kind == dto::ModelChangeKind::Addition)
    );
    assert_eq!(
        service.get("administrator", &first.id.0).await.unwrap(),
        first
    );
    assert_eq!(value(&service.submit(create.clone()).await.unwrap()), first);
    // A reconnect retrieves the exact immutable assessment and target projection.
    let reopened = ControlStore::connect(runtime).await.unwrap();
    let saved = reopened.model_preview(&first.id.0).await.unwrap();
    assert_eq!(saved.input.desired.len(), 8);
    assert_eq!(
        saved.input.source,
        serde_json::from_value(source.clone()).unwrap()
    );
    assert!(saved.input.scope.definitions.is_empty());
    assert!(saved.input.review_evidence.is_empty());
    assert!(matches!(
        service
            .submit(request(source.clone(), "native-model:old"))
            .await,
        Err(Error::Precondition)
    ));
    let mut forged = request(source.clone(), "native-model:fixture-revision");
    forged.identity.payload["bundle"] = json!({});
    assert!(matches!(service.submit(forged).await, Err(Error::Invalid)));
    let mut conflicting = create.clone();
    conflicting.identity.payload["expected_model_revision"] = json!("native-model:changed");
    assert!(matches!(
        service.submit(conflicting).await,
        Err(Error::Conflict)
    ));
    let mut denied = create.clone();
    denied.principal = "reader".into();
    assert!(matches!(service.submit(denied).await, Err(Error::NotFound)));
    assert!(matches!(
        service.get("reader", &first.id.0).await,
        Err(Error::NotFound)
    ));
    mode.store(1, Ordering::SeqCst);
    let equivalent = value(
        &service
            .submit(request(source.clone(), "native-model:fixture-revision"))
            .await
            .unwrap(),
    );
    assert!(equivalent.can_apply);
    assert!(
        equivalent
            .changes
            .iter()
            .all(|c| c.kind == dto::ModelChangeKind::Equivalent)
    );
    mode.store(2, Ordering::SeqCst);
    let incompatible = value(
        &service
            .submit(request(source.clone(), "native-model:fixture-revision"))
            .await
            .unwrap(),
    );
    assert!(!incompatible.can_apply);
    assert!(
        incompatible
            .blockers
            .iter()
            .any(|b| b.code == "missing_required_values")
    );
    mode.store(9, Ordering::SeqCst);
    assert!(matches!(
        service.submit(create.clone()).await,
        Err(Error::NotFound)
    ));
    mode.store(0, Ordering::SeqCst);
    // Expiration never rewrites an accepted operation's historical result.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(matches!(
        service.get("administrator", &first.id.0).await,
        Err(Error::Expired)
    ));
    assert_eq!(value(&service.submit(create).await.unwrap()), first);
    let after = store.installation().await.unwrap().unwrap();
    assert_eq!(before.epoch, after.epoch);
    assert_eq!(before.active_family, after.active_family);
    assert_eq!(before.mode, after.mode);
    assert!(
        store
            .model_scope(&saved.input.package_id, &saved.input.generation)
            .await
            .unwrap()
            .definitions
            .is_empty()
    );
    reopened.close().await;
    store.close().await;
}
