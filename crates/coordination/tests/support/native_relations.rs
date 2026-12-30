//! Relation operations use actual coordinator decisions on the copied native DB.
use super::support::failure;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::MutationError,
    records::{ReadError, ReadSettings},
    relations::{
        NativeRelationKey, PlannedRelation, RelationBrowse, RelationCommand, RelationReader,
        RelationWriter,
    },
};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
};
use openmis_domain::{
    metadata::definitions::EntityKind,
    relations::{Endpoint, RelationInput, RelationKind},
};
use serde_json::json;
use sqlx::PgPool;
use std::{collections::BTreeMap, time::Duration};

fn settings() -> ReadSettings {
    ReadSettings {
        max_page_size: 256,
        max_scan: 1024,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    }
}
fn reader(pool: &PgPool, p: &Publication) -> RelationReader<Publication> {
    RelationReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        p.clone(),
        settings(),
    )
    .unwrap()
}
fn writer(pool: &PgPool, p: &Publication) -> RelationWriter<Publication> {
    RelationWriter::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        p.clone(),
        settings(),
    )
    .unwrap()
}
struct Adapter {
    writer: RelationWriter<Publication>,
    access: AccessDirectory,
    actor: String,
    command: Option<RelationCommand>,
    plan: Option<PlannedRelation>,
    expire: bool,
}
impl Adapter {
    fn new(pool: &PgPool, p: &Publication, actor: &str, command: RelationCommand) -> Self {
        Self {
            writer: writer(pool, p),
            access: AccessDirectory::new(pool.clone(), true),
            actor: actor.into(),
            command: Some(command),
            plan: None,
            expire: false,
        }
    }
}
impl Mutation for Adapter {
    fn databases(&self) -> Vec<String> {
        vec!["native-main".into()]
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let plan = self
            .writer
            .validate_in(
                v.connection("native-main")?,
                &self.actor,
                self.command.take().ok_or(CoordinatorError::Invalid)?,
            )
            .await
            .map_err(|error| {
                eprintln!("Native relation validation: {error}");
                failure(error)
            })?;
        let result = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets: vec![plan.id().into()],
            storage_trees: Default::default(),
            publication_scopes: plan.publication_scopes().to_vec(),
            storage: BTreeMap::new(),
        };
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let plan = self.plan.as_mut().ok_or(CoordinatorError::Invalid)?;
        plan.apply_in(w.connection("native-main")?)
            .await
            .map_err(failure)?;
        let identity = json!({"kind":"relation","id":plan.id()});
        Ok(CommitResult {
            body: identity.to_string(),
            identity,
        })
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        let c = w.connection("native-main")?;
        if self.expire {
            sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1").bind(&self.actor).execute(&mut *c).await.map_err(|_|CoordinatorError::Unavailable)?;
        }
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(c, &self.access)
            .await
            .map_err(failure)
    }
}
struct Verifier {
    pool: PgPool,
    create: bool,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let id = v
            .operation
            .targets
            .first()
            .ok_or(CoordinatorError::Verification)?;
        let exists: bool=match NativeRelationKey::parse(id).map_err(|_|CoordinatorError::Verification)? {
            NativeRelationKey::ObjectProvenance(id)=>sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sample_relationships_all WHERE id=$1)").bind(id).fetch_one(&self.pool).await,
            NativeRelationKey::DatasetProvenance{parent,child,relationship}=>sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_set_relationships_all WHERE data_id_parent=$1 AND data_id_child=$2 AND relationship_id=$3)").bind(parent).bind(child).bind(relationship).fetch_one(&self.pool).await,
            NativeRelationKey::Semantic{owner,property}=>{let table=match owner{EntityKind::Collection=>"experiment_properties",EntityKind::Object=>"sample_properties",EntityKind::Dataset=>"data_set_properties"};sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=$1)"))).bind(property).fetch_one(&self.pool).await},
        }.map_err(|_|CoordinatorError::Verification)?;
        if exists != (self.create == (v.outcome == Outcome::Commit)) {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
struct Harness<'a> {
    coordinator: &'a Coordinator,
    p: &'a Publication,
    pool: &'a PgPool,
    actor: &'a str,
    unique: u128,
}
impl Harness<'_> {
    async fn execute(&self, label: &str, command: RelationCommand, expire: bool) -> String {
        let edge = match &command {
            RelationCommand::Create(edge) => edge.clone(),
            RelationCommand::Remove { id, .. } => {
                reader(self.pool, self.p)
                    .detail(self.actor, 0, id)
                    .await
                    .unwrap()
                    .edge
            }
        };
        let before = [
            endpoint_row(self.pool, &edge.source).await,
            endpoint_row(self.pool, &edge.target).await,
        ];
        let input = OperationRequest {
            principal: self.actor.into(),
            idempotency_key: format!("relation-{label}-{}", self.unique),
            identity: RequestIdentity {
                operation_id: "native_relation_fixture".into(),
                target: label.into(),
                payload: json!({"command":format!("{command:?}"),"expire":expire}),
                preconditions: BTreeMap::new(),
            },
        };
        let create = matches!(command, RelationCommand::Create(_));
        let verifier = Verifier {
            pool: self.pool.clone(),
            create,
        };
        let mut adapter = Adapter::new(self.pool, self.p, self.actor, command.clone());
        adapter.expire = expire;
        let Execution::Resolved(proof) = self
            .coordinator
            .execute(input.clone(), adapter, &verifier)
            .await
            .unwrap_or_else(|error| panic!("Relation {label}: {error:?}"))
        else {
            panic!("Relation must resolve")
        };
        assert!(
            matches!(
                reader(self.pool, self.p)
                    .list(self.actor, 0, &edge.source, RelationBrowse::first(16))
                    .await,
                Err(ReadError::Unavailable)
            ),
            "Resolved relation changes must remain hidden before publication"
        );
        let result = self.p.publish(proof).await.unwrap();
        assert_eq!(
            result.state,
            if expire {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        assert!(matches!(
            self.coordinator
                .execute(
                    input,
                    Adapter::new(self.pool, self.p, self.actor, command),
                    &verifier
                )
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        let after = [
            endpoint_row(self.pool, &edge.source).await,
            endpoint_row(self.pool, &edge.target).await,
        ];
        if expire {
            assert_eq!(
                before, after,
                "Aborted relation edits cannot touch either endpoint"
            );
        } else {
            for (old, new) in before.iter().zip(&after) {
                assert_eq!(
                    old["version"], new["version"],
                    "Native relation edits leave endpoint versions unchanged"
                );
                assert_eq!(old["registration_timestamp"], new["registration_timestamp"]);
            }
            assert_eq!(
                after[0]["pers_id_modifier"].as_i64().unwrap().to_string(),
                self.actor
            );
            if edge.kind == RelationKind::ParentChild {
                assert_eq!(
                    after[1]["pers_id_modifier"].as_i64().unwrap().to_string(),
                    self.actor
                );
                assert_eq!(
                    after[0]["modification_timestamp"],
                    after[1]["modification_timestamp"]
                );
            } else {
                assert_eq!(
                    before[1], after[1],
                    "A semantic reference edit does not touch the referenced object"
                );
            }
        }
        result.targets[0].clone()
    }
    async fn remove(&self, label: &str, id: &str) {
        let relation = reader(self.pool, self.p)
            .detail(self.actor, 0, id)
            .await
            .unwrap();
        self.execute(
            label,
            RelationCommand::Remove {
                id: id.into(),
                expected_revision: relation.revision,
            },
            false,
        )
        .await;
        assert!(matches!(
            reader(self.pool, self.p).detail(self.actor, 0, id).await,
            Err(ReadError::NotFound)
        ));
    }
    async fn rejected(&self, command: RelationCommand, expected: MutationError) {
        let mut tx = self.pool.begin().await.unwrap();
        assert_eq!(
            writer(self.pool, self.p)
                .validate_in(&mut tx, self.actor, command)
                .await
                .err(),
            Some(expected)
        );
        tx.rollback().await.unwrap();
    }
}
async fn endpoint_row(pool: &PgPool, endpoint: &Endpoint) -> serde_json::Value {
    let (table, id) = match endpoint.kind {
        EntityKind::Object => ("samples_all", "perm_id"),
        EntityKind::Collection => ("experiments_all", "perm_id"),
        EntityKind::Dataset => ("data_all", "code"),
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(r) FROM {table} r WHERE {id}=$1"
    )))
    .bind(&endpoint.id)
    .fetch_one(pool)
    .await
    .unwrap()
}
fn edge(kind: EntityKind, parent: &str, child: &str) -> RelationInput {
    RelationInput {
        kind: RelationKind::ParentChild,
        source: Endpoint {
            kind,
            id: parent.into(),
        },
        target: Endpoint {
            kind,
            id: child.into(),
        },
        property_code: None,
    }
}
pub async fn run(
    coordinator: &Coordinator,
    p: &Publication,
    pool: &PgPool,
    actor: &str,
    unique: u128,
    object: &str,
    dataset: &str,
) {
    let h = Harness {
        coordinator,
        p,
        pool,
        actor,
        unique,
    };
    let references:Vec<String>=sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE t.code='OM_FIXTURE_REFERENCE' ORDER BY s.id LIMIT 2").fetch_all(pool).await.unwrap();
    assert_eq!(references.len(), 2);
    let a = edge(EntityKind::Object, &references[0], object);
    let b = edge(EntityKind::Object, object, &references[1]);
    let first = h
        .execute("object-a", RelationCommand::Create(a.clone()), false)
        .await;
    let second = h
        .execute("object-b", RelationCommand::Create(b), false)
        .await;
    h.rejected(RelationCommand::Create(a), MutationError::Conflict)
        .await;
    h.rejected(
        RelationCommand::Create(edge(EntityKind::Object, &references[1], &references[0])),
        MutationError::Invalid,
    )
    .await;
    h.rejected(
        RelationCommand::Create(edge(EntityKind::Object, object, object)),
        MutationError::Invalid,
    )
    .await;
    h.rejected(
        RelationCommand::Remove {
            id: first.clone(),
            expected_revision: "stale".into(),
        },
        MutationError::Precondition,
    )
    .await;
    h.remove("object-b-remove", &second).await;
    h.remove("object-a-remove", &first).await;
    h.execute(
        "object-abort",
        RelationCommand::Create(edge(EntityKind::Object, &references[0], object)),
        true,
    )
    .await;
    let other: String =
        sqlx::query_scalar("SELECT code FROM data_all WHERE code<>$1 AND del_id IS NULL AND data_set_kind='CONTAINER' ORDER BY id LIMIT 1")
            .bind(dataset)
            .fetch_one(pool)
            .await
            .unwrap();
    let id = h
        .execute(
            "dataset-a",
            RelationCommand::Create(edge(EntityKind::Dataset, &other, dataset)),
            false,
        )
        .await;
    h.rejected(
        RelationCommand::Create(edge(EntityKind::Dataset, dataset, &other)),
        MutationError::Invalid,
    )
    .await;
    let previous_revision = reader(pool, p)
        .detail(actor, 0, &id)
        .await
        .unwrap()
        .revision;
    h.remove("dataset-a-remove", &id).await;
    let recreated = h
        .execute(
            "dataset-readd",
            RelationCommand::Create(edge(EntityKind::Dataset, &other, dataset)),
            false,
        )
        .await;
    assert_eq!(
        recreated, id,
        "Native dataset edges retain the same composite identity on recreation"
    );
    assert_ne!(
        reader(pool, p)
            .detail(actor, 0, &id)
            .await
            .unwrap()
            .revision,
        previous_revision
    );
    h.rejected(
        RelationCommand::Remove {
            id: id.clone(),
            expected_revision: previous_revision,
        },
        MutationError::Precondition,
    )
    .await;
    h.remove("dataset-readd-remove", &id).await;
    // The created object's seed properties already contain both references.
    let before = reader(pool, p)
        .list(
            actor,
            0,
            &Endpoint {
                kind: EntityKind::Object,
                id: object.into(),
            },
            RelationBrowse::first(16),
        )
        .await
        .unwrap();
    let semantic = before
        .items
        .iter()
        .find(|r| {
            r.edge.property_code.as_deref() == Some("OM_FIXTURE_MULTI_SAMPLE")
                && r.edge.target.id == references[0]
        })
        .unwrap()
        .clone();
    h.remove("semantic-remove", &semantic.id).await;
    let after = reader(pool, p)
        .list(actor, 0, &semantic.edge.source, RelationBrowse::first(16))
        .await
        .unwrap();
    assert_eq!(after.items.len() + 1, before.items.len());
    for r in &before.items {
        if r.id != semantic.id {
            assert!(after.items.iter().any(|a| a.id == r.id && a.edge == r.edge));
        }
    }
    let restored = h
        .execute(
            "semantic-add",
            RelationCommand::Create(semantic.edge),
            false,
        )
        .await;
    assert_ne!(
        restored, semantic.id,
        "Deleted native property IDs must not be reused"
    );
    guards(&h, object, dataset, &references[0], &other).await;
}

async fn guards(h: &Harness<'_>, object: &str, dataset: &str, reference: &str, other: &str) {
    let internal: String=sqlx::query_scalar("SELECT d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE t.code='FILES' AND t.is_managed_internally ORDER BY d.id LIMIT 1").fetch_one(h.pool).await.unwrap();
    h.rejected(
        RelationCommand::Create(edge(EntityKind::Dataset, &internal, dataset)),
        MutationError::Protected,
    )
    .await;
    for (kind, parent, child, table, column) in [
        (
            EntityKind::Object,
            reference,
            object,
            "samples_all",
            "perm_id",
        ),
        (EntityKind::Dataset, other, dataset, "data_all", "code"),
    ] {
        for (frozen, rejected) in [(true, true), (false, false)] {
            let mut tx = h.pool.begin().await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET frozen=$2,frozen_for_children=true WHERE {column}=$1"
            )))
            .bind(parent)
            .bind(frozen)
            .execute(&mut *tx)
            .await
            .unwrap();
            let result = writer(h.pool, h.p)
                .validate_in(
                    &mut tx,
                    h.actor,
                    RelationCommand::Create(edge(kind, parent, child)),
                )
                .await;
            if rejected {
                assert_eq!(result.err(), Some(MutationError::Protected));
            } else {
                assert!(
                    result.is_ok(),
                    "A specific freeze flag only applies when the endpoint is frozen"
                );
            }
            tx.rollback().await.unwrap();
        }
        let mut held = h.pool.begin().await.unwrap();
        let _plan = writer(h.pool, h.p)
            .validate_in(
                &mut held,
                h.actor,
                RelationCommand::Create(edge(kind, parent, child)),
            )
            .await
            .unwrap();
        let mut competing = h.pool.begin().await.unwrap();
        let result = writer(h.pool, h.p)
            .validate_in(
                &mut competing,
                h.actor,
                RelationCommand::Create(edge(kind, child, parent)),
            )
            .await;
        assert_eq!(
            result.err(),
            Some(MutationError::Busy),
            "Concurrent graph changes must serialize before reachability checks"
        );
        competing.rollback().await.unwrap();
        held.rollback().await.unwrap();
    }
    let source = Endpoint {
        kind: EntityKind::Object,
        id: object.into(),
    };
    let existing = reader(h.pool, h.p)
        .list(h.actor, 0, &source, RelationBrowse::first(16))
        .await
        .unwrap()
        .items
        .into_iter()
        .find(|r| r.edge.property_code.as_deref() == Some("OM_FIXTURE_SAMPLE"))
        .unwrap();
    h.rejected(
        RelationCommand::Create(existing.edge.clone()),
        MutationError::Conflict,
    )
    .await;
    h.rejected(
        RelationCommand::Create(RelationInput {
            target: source.clone(),
            ..existing.edge.clone()
        }),
        MutationError::Conflict,
    )
    .await;
    h.rejected(
        RelationCommand::Create(RelationInput {
            property_code: Some("OM_FIXTURE_VARCHAR".into()),
            ..existing.edge
        }),
        MutationError::Invalid,
    )
    .await;
    h.rejected(
        RelationCommand::Create(RelationInput {
            kind: RelationKind::SemanticReference,
            source: source.clone(),
            target: source,
            property_code: Some("OM_FIXTURE_MULTI_SAMPLE".into()),
        }),
        MutationError::NotFound,
    )
    .await;
}
