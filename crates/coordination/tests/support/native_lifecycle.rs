//! Actual prepare/decision/publication roundtrips on copied native databases.
use super::support::{failure, reader};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    lifecycle::{LifecycleCommand, LifecycleWriter, PlannedLifecycle},
    mutations::MutationError,
    records::{ReadError, RecordKind},
};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
};
use openmis_domain::entities::lifecycle::DeletionReason;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::BTreeMap;

struct Adapter {
    writer: LifecycleWriter<Publication>,
    access: AccessDirectory,
    actor: String,
    command: Option<LifecycleCommand>,
    plan: Option<PlannedLifecycle>,
    expire: bool,
}
impl Adapter {
    fn new(pool: &PgPool, p: &Publication, actor: &str, command: LifecycleCommand) -> Self {
        Self {
            writer: LifecycleWriter::new(AccessDirectory::new(pool.clone(), true), reader(pool, p)),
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
            .map_err(|e| {
                eprintln!("Native lifecycle validation: {e}");
                failure(e)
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
            .map_err(|e| {
                eprintln!("Native lifecycle apply: {e}");
                failure(e)
            })?;
        let identity = json!({"kind":"lifecycle","id":plan.id()});
        Ok(CommitResult {
            body: json!({"kind":"lifecycle","id":plan.id(),"deletion_id":plan.deletion_id()})
                .to_string(),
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
            .map_err(|e| {
                eprintln!("Native lifecycle recheck: {e}");
                failure(e)
            })
    }
}
fn table(kind: RecordKind) -> &'static str {
    match kind {
        RecordKind::Spaces => "spaces",
        RecordKind::Projects => "projects",
        RecordKind::Collections => "experiments_all",
        RecordKind::Objects => "samples_all",
        RecordKind::Datasets => "data_all",
    }
}
fn id_column(kind: RecordKind) -> &'static str {
    if matches!(kind, RecordKind::Spaces | RecordKind::Datasets) {
        "code"
    } else {
        "perm_id"
    }
}
async fn row(pool: &PgPool, kind: RecordKind, id: &str) -> Value {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(r) FROM {} r WHERE {}=$1",
        table(kind),
        id_column(kind)
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
    .unwrap()
    .unwrap_or(Value::Null)
}
struct Verifier {
    pool: PgPool,
    kind: RecordKind,
    id: String,
    before: bool,
    after: bool,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let query = if matches!(self.kind, RecordKind::Spaces | RecordKind::Projects) {
            format!(
                "SELECT NOT EXISTS(SELECT 1 FROM {} WHERE {}=$1)",
                table(self.kind),
                id_column(self.kind)
            )
        } else {
            format!(
                "SELECT del_id IS NOT NULL FROM {} WHERE {}=$1",
                table(self.kind),
                id_column(self.kind)
            )
        };
        let deleted: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(query))
            .bind(&self.id)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        if deleted
            == if v.outcome == Outcome::Commit {
                self.after
            } else {
                self.before
            }
        {
            Ok(())
        } else {
            Err(CoordinatorError::Verification)
        }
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
    async fn command(&self, kind: RecordKind, id: &str, restore: bool) -> LifecycleCommand {
        let expected_revision = reader(self.pool, self.p)
            .detail(self.actor, 0, kind, id)
            .await
            .unwrap()
            .revision()
            .into();
        if restore {
            LifecycleCommand::Restore {
                kind,
                id: id.into(),
                expected_revision,
            }
        } else {
            LifecycleCommand::Delete {
                kind,
                id: id.into(),
                expected_revision,
                reason: DeletionReason::parse(Some("Rust lifecycle roundtrip".into())).unwrap(),
            }
        }
    }
    async fn execute(&self, label: &str, command: LifecycleCommand, expire: bool) -> Value {
        let kind = command.kind();
        let id = command.id().to_owned();
        let before = row(self.pool, kind, &id).await;
        let delete = matches!(command, LifecycleCommand::Delete { .. });
        let restore = matches!(command, LifecycleCommand::Restore { .. });
        let input = OperationRequest {
            principal: self.actor.into(),
            idempotency_key: format!("lifecycle-{label}-{}", self.unique),
            identity: RequestIdentity {
                operation_id: "native_lifecycle_fixture".into(),
                target: id.clone(),
                payload: json!({"command":format!("{command:?}"),"expire":expire}),
                preconditions: BTreeMap::new(),
            },
        };
        let verifier = Verifier {
            pool: self.pool.clone(),
            kind,
            id: id.clone(),
            before: !before["del_id"].is_null(),
            after: delete,
        };
        let mut result = None;
        for attempt in 0..10 {
            let mut adapter = Adapter::new(self.pool, self.p, self.actor, command.clone());
            adapter.expire = expire;
            match self
                .coordinator
                .execute(input.clone(), adapter, &verifier)
                .await
            {
                // Native lifecycle planning deliberately takes NOWAIT table
                // locks. Autovacuum or a concurrent reader's lock can defer
                // pre-admission validation without creating any write intent.
                Err(CoordinatorError::Busy) if attempt < 9 => {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await
                }
                execution => {
                    result = Some(execution);
                    break;
                }
            }
        }
        let Execution::Resolved(proof) = result
            .expect("bounded validation attempts")
            .unwrap_or_else(|e| panic!("Lifecycle {label}: {e:?}"))
        else {
            panic!("Lifecycle must resolve")
        };
        assert!(
            matches!(
                reader(self.pool, self.p)
                    .detail(self.actor, 0, kind, &id)
                    .await,
                Err(ReadError::Unavailable)
            ),
            "Unpublished lifecycle must remain hidden"
        );
        let receipt = self.p.publish(proof).await.unwrap();
        assert_eq!(
            receipt.state,
            if expire {
                OperationState::Failed
            } else {
                OperationState::Completed
            },
            "{label}: {:?}",
            receipt.error_code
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
        let after = row(self.pool, kind, &id).await;
        if expire {
            assert_eq!(before, after);
            return Value::Null;
        }
        if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
            assert!(after.is_null());
            return serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
        }
        for field in [
            "code",
            "perm_id",
            "version",
            "registration_timestamp",
            "pers_id_registerer",
            "expe_id",
            "samp_id",
            "proj_id",
        ] {
            assert_eq!(before[field], after[field], "{label}: {field}");
        }
        if delete {
            assert_eq!(after["del_id"], after["orig_del"]);
            assert!(after["del_id"].is_i64());
        }
        if restore {
            assert!(after["del_id"].is_null());
            assert!(after["orig_del"].is_null());
        }
        serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap()
    }
    async fn rejected(&self, command: LifecycleCommand, expected: MutationError) {
        let mut tx = self.pool.begin().await.unwrap();
        let result = LifecycleWriter::new(
            AccessDirectory::new(self.pool.clone(), true),
            reader(self.pool, self.p),
        )
        .validate_in(&mut tx, self.actor, command)
        .await
        .err();
        assert_eq!(result, Some(expected));
        tx.rollback().await.unwrap();
    }
}
pub async fn run(
    coordinator: &Coordinator,
    p: &Publication,
    pool: &PgPool,
    actor: &str,
    unique: u128,
    nested_object: &str,
    _dataset: &str,
) {
    let h = Harness {
        coordinator,
        p,
        pool,
        actor,
        unique,
    };
    h.rejected(
        h.command(RecordKind::Objects, nested_object, false).await,
        MutationError::Unsupported,
    )
    .await;
    let (object, dataset, collection) = Box::pin(super::creation_support::lifecycle_fixture(
        coordinator,
        p,
        pool,
        actor,
        unique,
    ))
    .await;
    let object = object.as_str();
    let dataset = dataset.as_str();
    let physical:String=sqlx::query_scalar("SELECT d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE d.data_set_kind='PHYSICAL' AND NOT t.is_managed_internally AND d.del_id IS NULL ORDER BY d.id LIMIT 1").fetch_one(pool).await.unwrap();
    let linked:String=sqlx::query_scalar("SELECT d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE d.data_set_kind='LINK' AND NOT t.is_managed_internally AND d.del_id IS NULL ORDER BY d.id LIMIT 1").fetch_one(pool).await.unwrap();
    let storage_before = storage_rows(pool).await;
    for (label, kind, id) in [
        ("dataset", RecordKind::Datasets, dataset),
        ("object", RecordKind::Objects, object),
        ("physical", RecordKind::Datasets, physical.as_str()),
        ("linked", RecordKind::Datasets, linked.as_str()),
    ] {
        let command = h.command(kind, id, false).await;
        let receipt = h
            .execute(&format!("delete-{label}"), command.clone(), false)
            .await;
        h.rejected(command, MutationError::Precondition).await;
        h.rejected(h.command(kind, id, false).await, MutationError::Conflict)
            .await;
        h.execute(
            &format!("restore-abort-{label}"),
            h.command(kind, id, true).await,
            true,
        )
        .await;
        h.execute(
            &format!("restore-{label}"),
            h.command(kind, id, true).await,
            false,
        )
        .await;
        let remains: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM deletions WHERE id=$1)")
                .bind(receipt["deletion_id"].as_i64().unwrap())
                .fetch_one(pool)
                .await
                .unwrap();
        assert!(!remains, "A restored native batch must be removed");
    }
    h.execute(
        "delete-abort",
        h.command(RecordKind::Objects, object, false).await,
        true,
    )
    .await;
    let earlier = h
        .execute(
            "independent-dataset",
            h.command(RecordKind::Datasets, dataset, false).await,
            false,
        )
        .await;
    h.execute(
        "owner-with-earlier-dataset",
        h.command(RecordKind::Objects, object, false).await,
        false,
    )
    .await;
    h.rejected(
        h.command(RecordKind::Datasets, dataset, true).await,
        MutationError::Conflict,
    )
    .await;
    h.execute(
        "restore-owner-only",
        h.command(RecordKind::Objects, object, true).await,
        false,
    )
    .await;
    assert_eq!(
        row(pool, RecordKind::Datasets, dataset).await["del_id"],
        earlier["deletion_id"],
        "Restoring an owner must preserve a dataset's earlier batch"
    );
    h.execute(
        "restore-independent-dataset",
        h.command(RecordKind::Datasets, dataset, true).await,
        false,
    )
    .await;
    h.execute(
        "delete-collection",
        h.command(RecordKind::Collections, &collection, false).await,
        false,
    )
    .await;
    h.execute(
        "restore-collection",
        h.command(RecordKind::Collections, &collection, true).await,
        false,
    )
    .await;
    for archive in [true, false] {
        let revision = reader(pool, p)
            .detail(actor, 0, RecordKind::Datasets, dataset)
            .await
            .unwrap()
            .revision()
            .to_owned();
        let command = if archive {
            LifecycleCommand::Archive {
                id: dataset.into(),
                expected_revision: revision,
            }
        } else {
            LifecycleCommand::Unarchive {
                id: dataset.into(),
                expected_revision: revision,
            }
        };
        let before = row(pool, RecordKind::Datasets, dataset).await;
        h.execute(
            if archive {
                "container-archive"
            } else {
                "container-unarchive"
            },
            command,
            false,
        )
        .await;
        assert_eq!(row(pool, RecordKind::Datasets, dataset).await, before);
    }
    assert_eq!(
        storage_rows(pool).await,
        storage_before,
        "Trash/restore must preserve physical and external-link storage metadata"
    );
    organization(&h).await;
}

async fn storage_rows(pool: &PgPool) -> Vec<Value> {
    let mut result = Vec::new();
    for table in ["external_data", "link_data", "content_copies"] {
        let rows: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT to_jsonb(r) FROM {table} r ORDER BY id"
        )))
        .fetch_all(pool)
        .await
        .unwrap();
        result.extend(rows);
    }
    result
}

async fn organization(h: &Harness<'_>) {
    let Harness {
        coordinator,
        p,
        pool,
        unique,
        ..
    } = h;
    let nonempty_project: String = sqlx::query_scalar("SELECT perm_id FROM projects WHERE code=$1")
        .bind(format!("PROJECT_{unique}"))
        .fetch_one(*pool)
        .await
        .unwrap();
    h.rejected(
        h.command(RecordKind::Projects, &nonempty_project, false)
            .await,
        MutationError::Conflict,
    )
    .await;
    let observer = AccessDirectory::new((*pool).clone(), true)
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let space = format!("GRANTED_{unique}");
    let empty_code = format!("LIFECYCLE_EMPTY_{unique}");
    let create =
        openmis_compatibility::openbis_7_0::mutations::OrganizationCommand::CreateProject {
            code: empty_code.clone(),
            space: space.clone(),
            description: None,
        };
    let verify = super::support::Verifier {
        pool: (*pool).clone(),
        code: empty_code,
        kind: RecordKind::Projects,
        description: None,
        actor: observer.clone(),
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            super::support::request(
                &observer,
                &format!("lifecycle-create-empty-project-{unique}"),
                &create,
            ),
            super::support::Adapter::new(pool, p, &observer, create),
            &verify,
        )
        .await
        .unwrap()
    else {
        panic!("Empty project creation must resolve")
    };
    let receipt = p.publish(proof).await.unwrap();
    let created: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    let own = Harness {
        actor: &observer,
        coordinator,
        p,
        pool,
        unique: *unique,
    };
    own.rejected(
        own.command(RecordKind::Spaces, &space, false).await,
        MutationError::Conflict,
    )
    .await;
    own.execute(
        "empty-project",
        own.command(RecordKind::Projects, created["id"].as_str().unwrap(), false)
            .await,
        false,
    )
    .await;
    own.execute(
        "empty-space",
        own.command(RecordKind::Spaces, &space, false).await,
        false,
    )
    .await;
    let removed:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM role_assignments r JOIN spaces s ON s.id=r.space_id WHERE s.code=$1)").bind(&space).fetch_one(*pool).await.unwrap();
    assert!(
        removed,
        "Permanent native space deletion must remove its scoped grants"
    );
}
