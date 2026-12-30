use super::support::{failure, reader};
use openmis_compatibility::openbis_7_0::storage::{
    AuxiliaryIdentity, AuxiliaryKind, DatasetCreatedNotification,
};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::normalize_value,
    mutations::{
        CreatePlacement, CreationKind, DatasetOwner, Metadata, MutationError, NativeMutationRules,
        PlannedCreation, ResearchCreation, ResearchUpdate, ResearchWriter,
    },
    records::{CanonicalRecord, RecordKind},
    research::object_in,
};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
};
use openmis_domain::entities::values::Properties;
use serde_json::json;
use sqlx::PgPool;
use std::collections::BTreeMap;

struct Adapter {
    writer: ResearchWriter<Publication>,
    access: AccessDirectory,
    actor: String,
    command: Option<ResearchCreation>,
    plan: Option<PlannedCreation>,
    message_identity: Option<AuxiliaryIdentity>,
    notification: Option<DatasetCreatedNotification>,
    expire: bool,
    invalid_identity: bool,
    oversized_result: bool,
}
impl Adapter {
    fn new(
        pool: &PgPool,
        publication: &Publication,
        actor: &str,
        command: ResearchCreation,
    ) -> Self {
        Self {
            writer: ResearchWriter::new(
                AccessDirectory::new(pool.clone(), true),
                reader(pool, publication),
            )
            .with_native_rules(NativeMutationRules::from_native_settings(
                Some(true),
                Some(".*"),
            )),
            access: AccessDirectory::new(pool.clone(), true),
            actor: actor.into(),
            message_identity: matches!(command.kind, CreationKind::ContainerDataset { .. }).then(
                || AuxiliaryIdentity {
                    kind: AuxiliaryKind::Messages,
                    database: std::env::var("OPENMIS_NATIVE_MESSAGES_DATABASE").unwrap(),
                    system_identifier: std::env::var("OPENMIS_NATIVE_MESSAGES_SYSTEM_IDENTIFIER")
                        .unwrap(),
                },
            ),
            notification: None,
            command: Some(command),
            plan: None,
            expire: false,
            invalid_identity: false,
            oversized_result: false,
        }
    }
}
impl Mutation for Adapter {
    fn databases(&self) -> Vec<String> {
        let mut resources = vec!["native-main".into()];
        if self.message_identity.is_some() {
            resources.push("native-messages".into());
        }
        resources
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let plan = self
            .writer
            .create_in(
                v.connection("native-main")?,
                &self.actor,
                self.command.take().ok_or(CoordinatorError::Invalid)?,
            )
            .await
            .map_err(failure)?;
        let mut allocated_ids = plan.allocated_ids().to_vec();
        if let Some(identity) = &self.message_identity {
            let notification = DatasetCreatedNotification::prepare_in(
                v.connection("native-messages")?,
                identity.clone(),
                plan.code(),
            )
            .await
            .map_err(failure)?;
            allocated_ids.extend(notification.allocated_ids().iter().cloned());
            self.notification = Some(notification);
        }
        let result = MutationPlan {
            allocated_ids,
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
        if let Some(notification) = &mut self.notification {
            notification
                .apply_in(w.connection("native-messages")?)
                .await
                .map_err(failure)?;
        }
        let mut body =
            json!({"kind":plan.kind().name(),"id":plan.id(),"code":plan.code()}).to_string();
        let mut identity = json!({"kind":plan.kind().name(),"id":plan.id()});
        if self.invalid_identity {
            identity["code"] = json!(plan.code());
        }
        if self.oversized_result {
            body = json!({"kind":plan.kind().name(),"padding":"x".repeat(8193)}).to_string();
        }
        Ok(CommitResult { body, identity })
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
            .map_err(failure)?;
        if let Some(notification) = &self.notification {
            notification
                .recheck_in(w.connection("native-messages")?)
                .await
                .map_err(failure)?;
        }
        Ok(())
    }
}
struct Verifier {
    pool: PgPool,
    kind: RecordKind,
    actor: String,
    expected_version: i32,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let id = v
            .operation
            .targets
            .first()
            .ok_or(CoordinatorError::Verification)?;
        let table = match self.kind {
            RecordKind::Collections => "experiments_all",
            RecordKind::Objects => "samples_all",
            RecordKind::Datasets => "data_all",
            _ => return Err(CoordinatorError::Invalid),
        };
        let column = if self.kind == RecordKind::Datasets {
            "code"
        } else {
            "perm_id"
        };
        let row:Option<(String,String,Option<String>,Option<i32>)>=sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT code,pers_id_registerer::text,pers_id_modifier::text,version FROM {table} WHERE {column}=$1"))).bind(id).fetch_optional(&self.pool).await.map_err(|_|CoordinatorError::Verification)?;
        if self.kind == RecordKind::Datasets {
            verify_notification(v, id).await?;
        }
        if v.outcome == Outcome::Abort {
            return if row.is_none() {
                Ok(())
            } else {
                Err(CoordinatorError::Verification)
            };
        }
        let row = row.ok_or(CoordinatorError::Verification)?;
        if row.1 != self.actor
            || row.2.as_deref() != Some(&self.actor)
            || row.3 != Some(self.expected_version)
            || v.result_identity.and_then(|r| r["id"].as_str()) != Some(id)
            || v.result_body
                .and_then(|body| serde_json::from_str::<serde_json::Value>(body).ok())
                .as_ref()
                .and_then(|r| r["code"].as_str())
                != Some(&row.0)
        {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
fn request(actor: &str, key: String, command: &ResearchCreation) -> OperationRequest {
    OperationRequest {
        principal: actor.into(),
        idempotency_key: key.clone(),
        identity: RequestIdentity {
            operation_id: "native_creation_fixture".into(),
            target: key,
            payload: json!({"command":format!("{command:?}")}),
            preconditions: BTreeMap::new(),
        },
    }
}
struct Harness<'a> {
    coordinator: &'a Coordinator,
    publication: &'a Publication,
    pool: &'a PgPool,
    actor: &'a str,
    unique: u128,
}
impl Harness<'_> {
    async fn create(&self, label: &str, kind: RecordKind, command: ResearchCreation) -> String {
        let verifier = Verifier {
            pool: self.pool.clone(),
            kind,
            actor: self.actor.into(),
            expected_version: i32::from(matches!(
                &command.kind,
                CreationKind::Object {
                    container: Some(_),
                    ..
                }
            )),
        };
        let input = request(
            self.actor,
            format!("create-{label}-{}", self.unique),
            &command,
        );
        let Execution::Resolved(proof) = self
            .coordinator
            .execute(
                input.clone(),
                Adapter::new(self.pool, self.publication, self.actor, command.clone()),
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Creation must resolve")
        };
        let result = self.publication.publish(proof).await.unwrap();
        assert_eq!(result.state, OperationState::Completed);
        let id = result.targets[0].clone();
        assert!(result.allocated_ids.contains(&id));
        assert!(matches!(
            self.coordinator
                .execute(
                    input,
                    Adapter::new(self.pool, self.publication, self.actor, command),
                    &verifier
                )
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        assert!(
            reader(self.pool, self.publication)
                .detail(self.actor, 0, kind, &id)
                .await
                .is_ok()
        );
        if kind == RecordKind::Datasets {
            let messages =
                super::support::pool(&std::env::var("OPENMIS_NATIVE_MESSAGES_URL").unwrap()).await;
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE meta_data=$1")
                .bind(json!({"dataSetCodes":["java.util.ArrayList",[id]]}))
                .fetch_one(&messages)
                .await
                .unwrap();
            assert_eq!(
                count, 1,
                "The same-key retry must not duplicate the native notification"
            );
        }
        id
    }
}
pub(super) async fn stamp(pool: &PgPool, kind: RecordKind, id: &str) -> (Option<i32>, i64) {
    let table = match kind {
        RecordKind::Projects => "projects",
        RecordKind::Collections => "experiments_all",
        RecordKind::Objects => "samples_all",
        _ => unreachable!(),
    };
    sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT version,(extract(epoch FROM modification_timestamp)*1000000)::bigint FROM {table} WHERE perm_id=$1"))).bind(id).fetch_one(pool).await.unwrap()
}
/// A separate lifecycle hierarchy retains movement's nested/cross-scope cases
/// as explicit rejection tests rather than altering their rows.
pub async fn lifecycle_fixture(
    coordinator: &Coordinator,
    publication: &Publication,
    pool: &PgPool,
    actor: &str,
    unique: u128,
) -> (String, String, String) {
    let h = Harness {
        coordinator,
        publication,
        pool,
        actor,
        unique,
    };
    let project: String = sqlx::query_scalar("SELECT perm_id FROM projects WHERE code=$1")
        .bind(format!("PROJECT_{unique}"))
        .fetch_one(pool)
        .await
        .unwrap();
    let collection = h
        .create(
            "lifecycle-collection",
            RecordKind::Collections,
            ResearchCreation {
                kind: CreationKind::Collection { project },
                code: Some(format!("LIFECYCLE_{unique}")),
                type_code: "OM_FIXTURE_COLLECTION".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await;
    let object = h
        .create(
            "lifecycle-owner",
            RecordKind::Objects,
            ResearchCreation {
                kind: CreationKind::Object {
                    placement: CreatePlacement::Collection(collection.clone()),
                    container: None,
                },
                code: Some(format!("LIFECYCLE_OWNER_{unique}")),
                type_code: "OM_FIXTURE_REFERENCE".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await;
    h.create(
        "lifecycle-component",
        RecordKind::Objects,
        ResearchCreation {
            kind: CreationKind::Object {
                placement: CreatePlacement::Collection(collection.clone()),
                container: Some(object.clone()),
            },
            code: Some(format!("LIFECYCLE_COMPONENT_{unique}")),
            type_code: "OM_FIXTURE_REFERENCE".into(),
            properties: Properties::new(),
            metadata: Metadata::new(),
        },
    )
    .await;
    let dataset = h
        .create(
            "lifecycle-dataset",
            RecordKind::Datasets,
            ResearchCreation {
                kind: CreationKind::ContainerDataset {
                    owner: DatasetOwner::Object(object.clone()),
                    datastore: "DSS1".into(),
                },
                code: None,
                type_code: "OM_FIXTURE_DATA".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await;
    (object, dataset, collection)
}

pub async fn run(
    coordinator: &Coordinator,
    publication: &Publication,
    pool: &PgPool,
    actor: &str,
    unique: u128,
) -> (String, String) {
    let harness = Harness {
        coordinator,
        publication,
        pool,
        actor,
        unique,
    };
    let project:String=sqlx::query_scalar("SELECT p.perm_id FROM projects p JOIN spaces s ON s.id=p.space_id WHERE s.code='OM_FIXTURE' ORDER BY p.id LIMIT 1").fetch_one(pool).await.unwrap();
    let project_before = stamp(pool, RecordKind::Projects, &project).await;
    let collection_command = ResearchCreation {
        kind: CreationKind::Collection {
            project: project.clone(),
        },
        code: Some(format!("rust_collection_{unique}")),
        type_code: "OM_FIXTURE_COLLECTION".into(),
        properties: Properties::new(),
        metadata: Metadata::from([("native_probe".into(), unique.to_string())]),
    };
    let collection = harness
        .create(
            "collection",
            RecordKind::Collections,
            collection_command.clone(),
        )
        .await;
    assert_eq!(
        stamp(pool, RecordKind::Projects, &project).await,
        project_before,
        "Collection creation must not touch the project"
    );
    let source: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(pool)
        .await
        .unwrap();
    let original = object_in(&mut pool.acquire().await.unwrap(), &source)
        .await
        .unwrap()
        .unwrap();
    let mut properties = original.entity.properties;
    properties.insert(
        "OM_FIXTURE_UNIQUE".into(),
        normalize_value("VARCHAR", &format!("unique-{unique}")).unwrap(),
    );
    let object_command = ResearchCreation {
        kind: CreationKind::Object {
            placement: CreatePlacement::Collection(collection.clone()),
            container: None,
        },
        code: None,
        type_code: "OM_FIXTURE_RECORD".into(),
        properties: properties.clone(),
        metadata: Metadata::new(),
    };
    let object = harness
        .create("object", RecordKind::Objects, object_command.clone())
        .await;
    let read = reader(pool, publication)
        .detail(actor, 0, RecordKind::Objects, &object)
        .await
        .unwrap();
    let CanonicalRecord::Object(read) = read else {
        unreachable!()
    };
    assert!(read.entity.code.starts_with("OM"));
    assert!(read.entity.code[2..].parse::<i32>().unwrap() > 1);
    assert!(read.entity.metadata.is_none());
    assert_eq!(read.entity.properties, properties);
    let project_after = stamp(pool, RecordKind::Projects, &project).await;
    assert_eq!(project_after.0, project_before.0);
    assert_eq!(project_after.1, read.entity.created.at_unix_micros);
    assert_eq!(
        stamp(pool, RecordKind::Collections, &collection).await.1,
        read.entity.created.at_unix_micros
    );
    let dataset_command = ResearchCreation {
        kind: CreationKind::ContainerDataset {
            owner: DatasetOwner::Object(object.clone()),
            datastore: "DSS1".into(),
        },
        code: None,
        type_code: "OM_FIXTURE_DATA".into(),
        properties: Properties::new(),
        metadata: Metadata::new(),
    };
    let dataset = harness
        .create("dataset", RecordKind::Datasets, dataset_command.clone())
        .await;
    let mut aborted = dataset_command.clone();
    aborted.code = Some(format!("ABORT_NOTIFICATION_{unique}"));
    let mut adapter = Adapter::new(pool, publication, actor, aborted.clone());
    adapter.expire = true;
    let verifier = Verifier {
        pool: pool.clone(),
        kind: RecordKind::Datasets,
        actor: actor.into(),
        expected_version: 0,
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(actor, format!("abort-notification-{unique}"), &aborted),
            adapter,
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Both native participants must resolve the abort")
    };
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    let read = reader(pool, publication)
        .detail(actor, 0, RecordKind::Datasets, &dataset)
        .await
        .unwrap();
    let CanonicalRecord::Dataset(read) = read else {
        unreachable!()
    };
    assert_eq!(read.entity.owner.object.as_deref(), Some(object.as_str()));
    assert_eq!(
        read.entity.owner.collection.as_deref(),
        Some(collection.as_str())
    );
    assert!(!read.entity.afs_data);
    assert_eq!(read.entity.native_valid, Some(false));
    assert!(read.entity.derived);
    assert_eq!(read.entity.accessed_at % 1000, 0);
    assert_eq!(
        stamp(pool, RecordKind::Projects, &project).await,
        project_after,
        "Dataset creation must not touch the project"
    );
    for (kind, id) in [
        (RecordKind::Objects, &object),
        (RecordKind::Collections, &collection),
    ] {
        assert_eq!(
            stamp(pool, kind, id).await.1,
            read.entity.created.at_unix_micros.unwrap()
        );
    }
    let destination_project: String =
        sqlx::query_scalar("SELECT perm_id FROM projects WHERE code=$1")
            .bind(format!("PROJECT_{unique}"))
            .fetch_one(pool)
            .await
            .unwrap();
    let destination_space: String = sqlx::query_scalar(
        "SELECT s.code FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1",
    )
    .bind(&destination_project)
    .fetch_one(pool)
    .await
    .unwrap();
    let destination_collection = harness
        .create(
            "destination_collection",
            RecordKind::Collections,
            ResearchCreation {
                kind: CreationKind::Collection {
                    project: destination_project.clone(),
                },
                code: Some(format!("rust_destination_{unique}")),
                ..collection_command.clone()
            },
        )
        .await;
    super::movement_support::run(super::movement_support::Fixture {
        coordinator,
        publication,
        pool,
        actor,
        unique,
        project: &project,
        collection: &collection,
        object: &object,
        dataset: &dataset,
        destination_space: &destination_space,
        destination_project: &destination_project,
        destination_collection: &destination_collection,
    })
    .await;
    let root_code: String = sqlx::query_scalar("SELECT code FROM samples_all WHERE perm_id=$1")
        .bind(&object)
        .fetch_one(pool)
        .await
        .unwrap();
    let root_version = stamp(pool, RecordKind::Objects, &object).await.0;
    let mut container = object.clone();
    let mut container_code = root_code;
    let mut root_after_component = None;
    let mut components = Vec::new();
    for label in ["component", "nested_component"] {
        let code = format!("rust_{label}_{unique}");
        let id = harness
            .create(
                label,
                RecordKind::Objects,
                ResearchCreation {
                    kind: CreationKind::Object {
                        placement: CreatePlacement::Collection(collection.clone()),
                        container: Some(container.clone()),
                    },
                    code: Some(code.clone()),
                    type_code: "OM_FIXTURE_REFERENCE".into(),
                    properties: Properties::new(),
                    metadata: Metadata::new(),
                },
            )
            .await;
        let CanonicalRecord::Object(created) = reader(pool, publication)
            .detail(actor, 0, RecordKind::Objects, &id)
            .await
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(
            created.entity.container.as_deref(),
            Some(container.as_str())
        );
        let prefix: String = sqlx::query_scalar("SELECT '/' || s.code || '/' || p.code || '/' FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1")
            .bind(&project).fetch_one(pool).await.unwrap();
        assert_eq!(
            created.entity.identifier.as_deref(),
            Some(format!("{prefix}{container_code}:{}", code.to_ascii_uppercase()).as_str())
        );
        assert_eq!(created.entity.version, Some(1));
        for (kind, parent) in [
            (RecordKind::Projects, &project),
            (RecordKind::Collections, &collection),
            (RecordKind::Objects, &container),
        ] {
            assert_eq!(
                stamp(pool, kind, parent).await.1,
                created.entity.created.at_unix_micros
            );
        }
        assert_eq!(
            stamp(pool, RecordKind::Objects, &object).await.0,
            root_version
        );
        if let Some(previous) = root_after_component {
            assert_eq!(
                stamp(pool, RecordKind::Objects, &object).await,
                previous,
                "Nested creation touches its immediate container, not the root ancestor"
            );
        } else {
            root_after_component = Some(stamp(pool, RecordKind::Objects, &object).await);
        }
        components.push(id.clone());
        container = id;
        container_code = code.to_ascii_uppercase();
    }
    let cross_scope = harness
        .create(
            "cross_scope_component",
            RecordKind::Objects,
            ResearchCreation {
                kind: CreationKind::Object {
                    placement: CreatePlacement::Collection(destination_collection.clone()),
                    container: Some(object.clone()),
                },
                code: Some(format!("rust_cross_scope_{unique}")),
                type_code: "OM_FIXTURE_REFERENCE".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await;
    components.push(cross_scope);
    let destination_dataset = harness
        .create(
            "destination_dataset",
            RecordKind::Datasets,
            ResearchCreation {
                kind: CreationKind::ContainerDataset {
                    owner: DatasetOwner::Collection(destination_collection.clone()),
                    datastore: "DSS1".into(),
                },
                code: None,
                type_code: "OM_FIXTURE_DATA".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await;
    super::movement_support::containment(
        super::movement_support::Fixture {
            coordinator,
            publication,
            pool,
            actor,
            unique,
            project: &project,
            collection: &collection,
            object: &object,
            dataset: &dataset,
            destination_space: &destination_space,
            destination_project: &destination_project,
            destination_collection: &destination_collection,
        },
        &components,
    )
    .await;
    super::project_movement_support::run(
        super::movement_support::Fixture {
            coordinator,
            publication,
            pool,
            actor,
            unique,
            project: &project,
            collection: &collection,
            object: &object,
            dataset: &dataset,
            destination_space: &destination_space,
            destination_project: &destination_project,
            destination_collection: &destination_collection,
        },
        &destination_dataset,
        components.last().unwrap(),
    )
    .await;
    let verifier = Verifier {
        pool: pool.clone(),
        kind: RecordKind::Objects,
        actor: actor.into(),
        expected_version: 0,
    };
    assert!(matches!(
        coordinator
            .execute(
                request(actor, format!("unique-conflict-{unique}"), &object_command),
                Adapter::new(pool, publication, actor, object_command),
                &verifier
            )
            .await,
        Err(CoordinatorError::Conflict)
    ));
    let mut parallel = Vec::new();
    let mut shared = None;
    for (label, placement) in [
        ("shared", CreatePlacement::Shared),
        ("space", CreatePlacement::Space("OM_FIXTURE".into())),
        ("project", CreatePlacement::Project(project.clone())),
        ("parallel", CreatePlacement::Project(project.clone())),
    ] {
        let id = harness
            .create(
                label,
                RecordKind::Objects,
                ResearchCreation {
                    kind: CreationKind::Object {
                        placement,
                        container: None,
                    },
                    code: Some(format!("rust_{label}_{unique}")),
                    type_code: "OM_FIXTURE_REFERENCE".into(),
                    properties: Properties::new(),
                    metadata: Metadata::new(),
                },
            )
            .await;
        if label == "shared" {
            shared = Some(id.clone());
        }
        if label == "project" || label == "parallel" {
            parallel.push(id);
        }
    }
    let writer = ResearchWriter::new(
        AccessDirectory::new(pool.clone(), true),
        reader(pool, publication),
    );
    let mut transactions = Vec::new();
    for id in parallel {
        let before = reader(pool, publication)
            .detail(actor, 0, RecordKind::Objects, &id)
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        let mut plan = writer
            .update_in(
                &mut tx,
                actor,
                ResearchUpdate {
                    movement: None,
                    kind: openmis_domain::metadata::definitions::EntityKind::Object,
                    id,
                    expected_revision: before.revision().into(),
                    properties: BTreeMap::new(),
                    metadata: Some(Metadata::from([("parallel".into(), "allowed".into())])),
                },
            )
            .await
            .expect(
                "Independent objects in one project must not exclusively lock their shared parents",
            );
        plan.apply_in(&mut tx).await.unwrap();
        plan.recheck_in(&mut tx, &AccessDirectory::new(pool.clone(), true))
            .await
            .unwrap();
        transactions.push(tx);
    }
    for tx in transactions {
        tx.rollback().await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    let invalid = writer
        .create_in(
            &mut tx,
            actor,
            ResearchCreation {
                kind: CreationKind::ContainerDataset {
                    owner: DatasetOwner::Object(shared.unwrap()),
                    datastore: "DSS1".into(),
                },
                code: Some(format!("shared_dataset_{unique}")),
                type_code: "OM_FIXTURE_DATA".into(),
                properties: Properties::new(),
                metadata: Metadata::new(),
            },
        )
        .await
        .err();
    assert_eq!(
        invalid,
        Some(MutationError::Invalid),
        "Native datasets cannot be owned by shared objects"
    );
    tx.rollback().await.unwrap();
    let rejected = ResearchCreation {
        code: Some(format!("rust_abort_{unique}")),
        ..collection_command.clone()
    };
    let mut adapter = Adapter::new(pool, publication, actor, rejected.clone());
    adapter.expire = true;
    let verifier = Verifier {
        kind: RecordKind::Collections,
        ..verifier
    };
    let before = stamp(pool, RecordKind::Projects, &project).await;
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(actor, format!("creation-abort-{unique}"), &rejected),
            adapter,
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Creation rejection must resolve its abort")
    };
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    assert_eq!(stamp(pool, RecordKind::Projects, &project).await, before);
    for label in ["malformed_identity", "oversized_result"] {
        let command = ResearchCreation {
            code: Some(format!("rust_{label}_{unique}")),
            ..collection_command.clone()
        };
        let mut adapter = Adapter::new(pool, publication, actor, command.clone());
        adapter.invalid_identity = label == "malformed_identity";
        adapter.oversized_result = label == "oversized_result";
        let execution = coordinator
            .execute(
                request(actor, format!("create-{label}-{unique}"), &command),
                adapter,
                &verifier,
            )
            .await
            .unwrap();
        let Execution::Resolved(proof) = execution else {
            panic!("Invalid receipt must abort without leaving a prepared transaction")
        };
        assert_eq!(
            publication.publish(proof).await.unwrap().state,
            OperationState::Failed
        );
        assert_eq!(stamp(pool, RecordKind::Projects, &project).await, before);
    }
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE projects SET frozen=true,frozen_for_exp=true WHERE perm_id=$1")
        .bind(&project)
        .execute(&mut *tx)
        .await
        .unwrap();
    let writer = ResearchWriter::new(
        AccessDirectory::new(pool.clone(), true),
        reader(pool, publication),
    );
    let frozen_result = writer
        .create_in(
            &mut tx,
            actor,
            ResearchCreation {
                code: Some(format!("rust_frozen_{unique}")),
                ..collection_command
            },
        )
        .await
        .err();
    assert_eq!(frozen_result, Some(MutationError::Protected));
    tx.rollback().await.unwrap();
    (object, dataset)
}

async fn verify_notification(v: &Verification<'_>, dataset: &str) -> Result<(), CoordinatorError> {
    let id = v
        .operation
        .allocated_ids
        .iter()
        .find_map(|s| s.strip_prefix("native-message:"))
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or(CoordinatorError::Verification)?;
    let process = v
        .operation
        .allocated_ids
        .iter()
        .find_map(|s| s.strip_prefix("native-message-process:"))
        .ok_or(CoordinatorError::Verification)?;
    let messages =
        super::support::pool(&std::env::var("OPENMIS_NATIVE_MESSAGES_URL").unwrap()).await;
    let row:Option<(String,String,serde_json::Value,String,bool)>=sqlx::query_as("SELECT type,description,meta_data,process_id,consumption_timestamp IS NULL FROM messages WHERE id=$1").bind(id).fetch_optional(&messages).await.map_err(|_|CoordinatorError::Verification)?;
    if v.outcome == Outcome::Abort {
        return if row.is_none() {
            Ok(())
        } else {
            Err(CoordinatorError::Verification)
        };
    }
    let expected = (
        "openbis.common.dataSetCreated".to_owned(),
        format!("Created [{dataset}] data sets"),
        json!({"dataSetCodes":["java.util.ArrayList",[dataset]]}),
        process.to_owned(),
        true,
    );
    if row != Some(expected) {
        return Err(CoordinatorError::Verification);
    }
    Ok(())
}
