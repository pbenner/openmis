use super::support::{failure, reader};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::normalize_value,
    mutations::{
        Metadata, Movement, MutationError, NativeMutationRules, PlannedResearch, ResearchUpdate,
        ResearchWriter,
    },
    records::{CanonicalRecord, ReadError, RecordKind},
};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, Execution, Mutation, MutationPlan,
        ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationRequest, OperationState, Outcome, RequestIdentity},
    publication::Publication,
};
use openmis_domain::metadata::definitions::EntityKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy)]
enum Fault {
    None,
    Expire,
    Definition,
}
struct Adapter {
    writer: ResearchWriter<Publication>,
    access: AccessDirectory,
    actor: String,
    command: Option<ResearchUpdate>,
    plan: Option<PlannedResearch>,
    fault: Fault,
}
impl Adapter {
    fn new(pool: &PgPool, publication: &Publication, actor: &str, command: ResearchUpdate) -> Self {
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
            command: Some(command),
            plan: None,
            fault: Fault::None,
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
            .update_in(
                v.connection("native-main")?,
                &self.actor,
                self.command.take().ok_or(CoordinatorError::Invalid)?,
            )
            .await
            .map_err(failure)?;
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
        let identity = json!({"kind":plan.kind().name(),"id":plan.id()});
        Ok(CommitResult {
            body: identity.to_string(),
            identity,
        })
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        let c = w.connection("native-main")?;
        match self.fault {
            Fault::None => {}
            Fault::Expire => {
                sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1").bind(&self.actor).execute(&mut *c).await.map_err(|_|CoordinatorError::Unavailable)?;
            }
            Fault::Definition => {
                sqlx::query("UPDATE sample_types SET description=coalesce(description,'')||' transient test change' WHERE code='OM_FIXTURE_RECORD'").execute(&mut *c).await.map_err(|_|CoordinatorError::Unavailable)?;
            }
        }
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(c, &self.access)
            .await
            .map_err(|error| {
                eprintln!("Native research pre-prepare check: {error}");
                failure(error)
            })
    }
}
struct Verifier {
    pool: PgPool,
    kind: RecordKind,
    id: String,
    before: Option<Value>,
    after: Option<Value>,
    actor: String,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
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
        let row: (Option<Value>, Option<String>) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT meta_data,pers_id_modifier::text FROM {table} WHERE {column}=$1"
        )))
        .bind(&self.id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| CoordinatorError::Verification)?;
        let expected = if v.outcome == Outcome::Abort {
            &self.before
        } else {
            &self.after
        };
        if &row.0 != expected {
            return Err(CoordinatorError::Verification);
        }
        if v.outcome == Outcome::Commit
            && (row.1.as_deref() != Some(&self.actor)
                || v.result_identity.and_then(|r| r["id"].as_str()) != Some(&self.id))
        {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
fn request(actor: &str, key: String, command: &ResearchUpdate) -> OperationRequest {
    OperationRequest {
        principal: actor.into(),
        idempotency_key: key.clone(),
        identity: RequestIdentity {
            operation_id: "native_research_fixture".into(),
            target: key,
            payload: json!({"command":format!("{command:?}")}),
            preconditions: BTreeMap::new(),
        },
    }
}
fn fields(record: &CanonicalRecord) -> (Option<Value>, Option<i32>, i64) {
    let (meta, version, modified) = match record {
        CanonicalRecord::Collection(r) => (
            &r.entity.metadata,
            r.entity.version,
            r.entity.modified.at_unix_micros,
        ),
        CanonicalRecord::Object(r) => (
            &r.entity.metadata,
            r.entity.version,
            r.entity.modified.at_unix_micros,
        ),
        CanonicalRecord::Dataset(r) => (
            &r.entity.metadata,
            r.entity.version,
            r.entity.modified.at_unix_micros,
        ),
        _ => unreachable!(),
    };
    (
        meta.as_ref().map(|m| serde_json::from_str(m).unwrap()),
        version,
        modified.unwrap(),
    )
}

pub struct UpdateHarness<'a> {
    pub coordinator: &'a Coordinator,
    pub publication: &'a Publication,
    pub pool: &'a PgPool,
    pub actor: &'a str,
    pub unique: u128,
}
impl UpdateHarness<'_> {
    pub async fn move_record(
        &self,
        label: &str,
        kind: RecordKind,
        id: &str,
        movement: Movement,
        metadata: Option<Metadata>,
    ) -> CanonicalRecord {
        let before = reader(self.pool, self.publication)
            .detail(self.actor, 0, kind, id)
            .await
            .unwrap();
        let original = fields(&before).0;
        let after = metadata
            .as_ref()
            .map(|m| if m.is_empty() { None } else { Some(json!(m)) })
            .unwrap_or_else(|| original.clone());
        let command = ResearchUpdate {
            kind: match kind {
                RecordKind::Collections => EntityKind::Collection,
                RecordKind::Objects => EntityKind::Object,
                RecordKind::Datasets => EntityKind::Dataset,
                _ => unreachable!(),
            },
            id: id.into(),
            expected_revision: before.revision().into(),
            properties: BTreeMap::new(),
            metadata,
            movement: Some(movement),
        };
        let verifier = Verifier {
            pool: self.pool.clone(),
            kind,
            id: id.into(),
            before: original,
            after,
            actor: self.actor.into(),
        };
        let input = request(
            self.actor,
            format!("move-{label}-{}", self.unique),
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
            panic!("Movement must resolve")
        };
        assert_eq!(
            self.publication.publish(proof).await.unwrap().state,
            OperationState::Completed
        );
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
        reader(self.pool, self.publication)
            .detail(self.actor, 0, kind, id)
            .await
            .unwrap()
    }
}

pub async fn run(
    coordinator: &Coordinator,
    publication: &Publication,
    pool: &PgPool,
    actor: &str,
    unique: u128,
) {
    let object: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(pool)
        .await
        .unwrap();
    let collection:String=sqlx::query_scalar("SELECT e.perm_id FROM experiments_all e JOIN projects p ON p.id=e.proj_id JOIN spaces s ON s.id=p.space_id WHERE s.code='OM_FIXTURE' AND e.del_id IS NULL ORDER BY e.id LIMIT 1").fetch_one(pool).await.unwrap();
    let dataset:String=sqlx::query_scalar("SELECT code FROM data_all WHERE data_set_kind='CONTAINER' AND del_id IS NULL ORDER BY id LIMIT 1").fetch_one(pool).await.unwrap();
    for (kind, record_kind, id) in [
        (EntityKind::Collection, RecordKind::Collections, collection),
        (EntityKind::Object, RecordKind::Objects, object.clone()),
        (EntityKind::Dataset, RecordKind::Datasets, dataset),
    ] {
        let before = reader(pool, publication)
            .detail(actor, 0, record_kind, &id)
            .await
            .unwrap();
        let history_before = super::history_support::stored(pool, record_kind, &id).await;
        let original = fields(&before);
        let metadata = Metadata::from([("rust_probe".into(), unique.to_string())]);
        let properties = if kind == EntityKind::Object {
            BTreeMap::from([(
                "OM_FIXTURE_VARCHAR".into(),
                Some(normalize_value("VARCHAR", &format!("Rust committed {unique}")).unwrap()),
            )])
        } else {
            BTreeMap::new()
        };
        let command = ResearchUpdate {
            movement: None,
            kind,
            id: id.clone(),
            expected_revision: before.revision().into(),
            properties,
            metadata: Some(metadata.clone()),
        };
        let verifier = Verifier {
            pool: pool.clone(),
            kind: record_kind,
            id: id.clone(),
            before: original.0.clone(),
            after: Some(json!(metadata)),
            actor: actor.into(),
        };
        let input = request(
            actor,
            format!("research-{record_kind:?}-{unique}"),
            &command,
        );
        let Execution::Resolved(proof) = coordinator
            .execute(
                input.clone(),
                Adapter::new(pool, publication, actor, command.clone()),
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Research update must resolve")
        };
        assert!(matches!(
            reader(pool, publication)
                .detail(actor, 0, record_kind, &id)
                .await,
            Err(ReadError::Unavailable)
        ));
        assert!(matches!(
            super::history_support::reader(pool, publication)
                .list(
                    actor,
                    0,
                    record_kind,
                    &id,
                    openmis_compatibility::openbis_7_0::history::HistoryBrowse::first(16)
                )
                .await,
            Err(ReadError::Unavailable)
        ));
        assert_eq!(
            publication.publish(proof).await.unwrap().state,
            OperationState::Completed
        );
        let history_committed = super::history_support::stored(pool, record_kind, &id).await;
        assert_eq!(
            history_committed.len(),
            history_before.len() + usize::from(kind == EntityKind::Object),
            "Only the changed property appends a native interval; metadata does not invent an entry"
        );
        for old in &history_before {
            assert!(
                history_committed.contains(old),
                "Previously stored native history remains unchanged"
            );
        }

        assert!(matches!(
            coordinator
                .execute(
                    input,
                    Adapter::new(pool, publication, actor, command.clone()),
                    &verifier
                )
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        assert_eq!(
            super::history_support::stored(pool, record_kind, &id).await,
            history_committed,
            "Same-key replay cannot append history twice"
        );
        let updated = reader(pool, publication)
            .detail(actor, 0, record_kind, &id)
            .await
            .unwrap();
        assert_eq!(fields(&updated).1, original.1.map(|v| v + 1));
        assert!(fields(&updated).2 > original.2);
        if let CanonicalRecord::Object(r) = &updated {
            assert_eq!(
                r.entity.properties["OM_FIXTURE_VARCHAR"],
                command.properties["OM_FIXTURE_VARCHAR"].clone().unwrap()
            );
        }
        assert!(matches!(
            coordinator
                .execute(
                    request(
                        actor,
                        format!("stale-research-{record_kind:?}-{unique}"),
                        &command
                    ),
                    Adapter::new(pool, publication, actor, command.clone()),
                    &verifier
                )
                .await,
            Err(CoordinatorError::Precondition)
        ));
        let mut equal = command.clone();
        equal.expected_revision = updated.revision().into();
        let Execution::Resolved(proof) = coordinator
            .execute(
                request(
                    actor,
                    format!("equal-research-{record_kind:?}-{unique}"),
                    &equal,
                ),
                Adapter::new(pool, publication, actor, equal),
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Equal update must resolve")
        };
        publication.publish(proof).await.unwrap();
        let equal = reader(pool, publication)
            .detail(actor, 0, record_kind, &id)
            .await
            .unwrap();
        assert_eq!(fields(&equal).1, fields(&updated).1);
        assert!(fields(&equal).2 > fields(&updated).2);
        assert_eq!(
            super::history_support::stored(pool, record_kind, &id).await,
            history_committed,
            "Stale and equal edits cannot append successful changes"
        );
        let clear = ResearchUpdate {
            movement: None,
            properties: BTreeMap::new(),
            metadata: Some(Metadata::new()),
            expected_revision: equal.revision().into(),
            ..command
        };
        let verifier = Verifier {
            before: fields(&equal).0,
            after: None,
            ..verifier
        };
        let Execution::Resolved(proof) = coordinator
            .execute(
                request(
                    actor,
                    format!("clear-research-{record_kind:?}-{unique}"),
                    &clear,
                ),
                Adapter::new(pool, publication, actor, clear),
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Clear must resolve")
        };
        publication.publish(proof).await.unwrap();
        let cleared = reader(pool, publication)
            .detail(actor, 0, record_kind, &id)
            .await
            .unwrap();
        assert!(fields(&cleared).0.is_none());
        assert_eq!(fields(&cleared).1, fields(&updated).1.map(|v| v + 1));
    }
    for (label, fault) in [
        ("expired", Fault::Expire),
        ("definition", Fault::Definition),
    ] {
        let before = reader(pool, publication)
            .detail(actor, 0, RecordKind::Objects, &object)
            .await
            .unwrap();
        let history_before =
            super::history_support::stored(pool, RecordKind::Objects, &object).await;
        let metadata = Metadata::from([("must_abort".into(), label.into())]);
        let command = ResearchUpdate {
            movement: None,
            kind: EntityKind::Object,
            id: object.clone(),
            expected_revision: before.revision().into(),
            properties: BTreeMap::from([(
                "OM_FIXTURE_VARCHAR".into(),
                Some(normalize_value("VARCHAR", &format!("must abort {label} {unique}")).unwrap()),
            )]),
            metadata: Some(metadata.clone()),
        };
        let verifier = Verifier {
            pool: pool.clone(),
            kind: RecordKind::Objects,
            id: object.clone(),
            before: fields(&before).0,
            after: Some(json!(metadata)),
            actor: actor.into(),
        };
        let mut adapter = Adapter::new(pool, publication, actor, command.clone());
        adapter.fault = fault;
        let Execution::Resolved(proof) = coordinator
            .execute(
                request(actor, format!("research-abort-{label}-{unique}"), &command),
                adapter,
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Recheck failure must resolve its abort")
        };
        assert_eq!(
            publication.publish(proof).await.unwrap().state,
            OperationState::Failed
        );
        assert_eq!(
            super::history_support::stored(pool, RecordKind::Objects, &object).await,
            history_before,
            "A pre-prepare rejection must roll back its native history append"
        );
        let after = reader(pool, publication)
            .detail(actor, 0, RecordKind::Objects, &object)
            .await
            .unwrap();
        assert_eq!(fields(&after), fields(&before));
    }
    let before = reader(pool, publication)
        .detail(actor, 0, RecordKind::Objects, &object)
        .await
        .unwrap();
    let command = ResearchUpdate {
        movement: None,
        kind: EntityKind::Object,
        id: object.clone(),
        expected_revision: before.revision().into(),
        properties: BTreeMap::new(),
        metadata: Some(Metadata::new()),
    };
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM samples_all WHERE perm_id=$1 FOR UPDATE")
        .bind(&object)
        .execute(&mut *held)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let writer = ResearchWriter::new(
        AccessDirectory::new(pool.clone(), true),
        reader(pool, publication),
    );
    assert!(matches!(
        tokio::time::timeout(
            Duration::from_millis(250),
            writer.update_in(&mut tx, actor, command)
        )
        .await
        .unwrap(),
        Err(MutationError::Busy)
    ));
    tx.rollback().await.unwrap();
    held.rollback().await.unwrap();
}
