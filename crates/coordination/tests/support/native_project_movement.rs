//! Project relocation retains native descendant attribution and access barriers.
use super::{
    movement_support::Fixture,
    support::{Adapter, reader, request},
};
use openmis_compatibility::openbis_7_0::{
    mutations::OrganizationCommand,
    records::{CanonicalRecord, ReadError, RecordKind},
};
use openmis_coordination::{
    coordinator::{CoordinatorError, Execution, ResultVerifier, Verification},
    operation::{OperationState, Outcome},
};
use serde_json::Value;
use sqlx::PgPool;

struct Verifier {
    pool: PgPool,
    id: String,
    before: Value,
    space: String,
    description: String,
    actor: String,
    version: i32,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let row: Value = sqlx::query_scalar("SELECT to_jsonb(p) FROM projects p WHERE perm_id=$1")
            .bind(&self.id)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        if v.outcome == Outcome::Abort {
            return if row == self.before {
                Ok(())
            } else {
                Err(CoordinatorError::Verification)
            };
        }
        let space: String = sqlx::query_scalar(
            "SELECT s.code FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1",
        )
        .bind(&self.id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| CoordinatorError::Verification)?;
        if space != self.space
            || row["description"].as_str() != Some(&self.description)
            || row["version"].as_i64() != Some(self.version.into())
            || row["pers_id_modifier"]
                .as_i64()
                .map(|v| v.to_string())
                .as_deref()
                != Some(&self.actor)
            || v.result_identity.and_then(|r| r["id"].as_str()) != Some(&self.id)
        {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
pub async fn run(f: Fixture<'_>, dataset: &str, component: &str) {
    let destination: String = sqlx::query_scalar(
        "SELECT s.code FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1",
    )
    .bind(f.project)
    .fetch_one(f.pool)
    .await
    .unwrap();
    let dataset_before: Value =
        sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE code=$1")
            .bind(dataset)
            .fetch_one(f.pool)
            .await
            .unwrap();
    let collection_before: Value = sqlx::query_scalar(
        "SELECT to_jsonb(e)-'tsvector_document' FROM experiments_all e WHERE perm_id=$1",
    )
    .bind(f.destination_collection)
    .fetch_one(f.pool)
    .await
    .unwrap();
    let component_before: Value =
        sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(component)
            .fetch_one(f.pool)
            .await
            .unwrap();
    let mut component_version = component_before["version"].as_i64().unwrap();
    let description = format!("moved project {}", f.unique);
    for (index, space) in [
        &destination,
        f.destination_space,
        f.destination_space,
        &destination,
    ]
    .into_iter()
    .enumerate()
    {
        let before = reader(f.pool, f.publication)
            .detail(f.actor, 0, RecordKind::Projects, f.destination_project)
            .await
            .unwrap();
        let CanonicalRecord::Project(project) = &before else {
            unreachable!()
        };
        let rejected = index == 3;
        let version = project.entity.version.unwrap() + i32::from(index != 2);
        let command = OrganizationCommand::UpdateProject {
            id: f.destination_project.into(),
            description: (index == 0).then(|| Some(description.clone())),
            space: Some(space.into()),
            expected_revision: before.revision().into(),
        };
        let native_before: Value =
            sqlx::query_scalar("SELECT to_jsonb(p) FROM projects p WHERE perm_id=$1")
                .bind(f.destination_project)
                .fetch_one(f.pool)
                .await
                .unwrap();
        let verifier = Verifier {
            pool: f.pool.clone(),
            id: f.destination_project.into(),
            before: native_before,
            space: space.into(),
            description: description.clone(),
            actor: f.actor.into(),
            version,
        };
        let input = request(
            f.actor,
            &format!("project-move-{index}-{}", f.unique),
            &command,
        );
        let mut adapter = Adapter::new(f.pool, f.publication, f.actor, command.clone());
        adapter.expire_before_prepare = rejected;
        let Execution::Resolved(proof) = f
            .coordinator
            .execute(input.clone(), adapter, &verifier)
            .await
            .unwrap()
        else {
            panic!("Project move must resolve")
        };
        if !rejected {
            assert!(
                matches!(
                    reader(f.pool, f.publication)
                        .detail(f.actor, 0, RecordKind::Datasets, dataset)
                        .await,
                    Err(ReadError::Unavailable)
                ),
                "The access and descendant publication scopes stay reserved"
            );
        }
        assert_eq!(
            f.publication.publish(proof).await.unwrap().state,
            if rejected {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        assert!(matches!(
            f.coordinator
                .execute(
                    input,
                    Adapter::new(f.pool, f.publication, f.actor, command),
                    &verifier
                )
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        if index < 2 {
            component_version += 1;
        }
        let row: Value =
            sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
                .bind(component)
                .fetch_one(f.pool)
                .await
                .unwrap();
        assert_eq!(row["version"].as_i64(), Some(component_version));
        assert_eq!(
            row["modification_timestamp"], component_before["modification_timestamp"],
            "Project relocation changes descendant versions but retains their native attribution"
        );
        assert_eq!(
            row["pers_id_modifier"],
            component_before["pers_id_modifier"]
        );
        let unchanged: Value =
            sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE code=$1")
                .bind(dataset)
                .fetch_one(f.pool)
                .await
                .unwrap();
        assert_eq!(unchanged, dataset_before);
        // The native database trigger refreshes its derived search vector while
        // preserving the collection's stored identity, version and attribution.
        let unchanged: Value = sqlx::query_scalar(
            "SELECT to_jsonb(e)-'tsvector_document' FROM experiments_all e WHERE perm_id=$1",
        )
        .bind(f.destination_collection)
        .fetch_one(f.pool)
        .await
        .unwrap();
        assert_eq!(unchanged, collection_before);
    }
}
