use super::model_fixture as fixture;
use super::*;
use openmis_compatibility::openbis_7_0::{
    afs::{AfsIncoming, AfsOwnerWriter},
    mutations::NativeMutationRules,
    records::ReadSettings,
    storage::{ShareBinding, StoreBinding},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::transfers::Error;
use openmis_server::services::{
    process_guidance::ProcessGuidance,
    transfers::{
        DatasetIncoming, NativeTransferAccess, NativeTransferDependencies, TransferAccess,
    },
};
use std::time::Duration;
#[path = "../physical_native/guidance.rs"]
mod guidance;

pub(super) async fn access(
    env: &setup::Environment,
    guidance: Option<ProcessGuidance>,
) -> (NativeTransferAccess, sqlx::PgPool) {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only=on")
                    .execute(c)
                    .await?;
                Ok(())
            })
        })
        .connect_with((*env.f.native.connect_options()).clone())
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SHOW default_transaction_read_only")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "on"
    );
    let uuid: String = sqlx::query_scalar("SELECT uuid FROM data_stores WHERE code='AFS'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let bindings = StoreBindings::new(vec![StoreBinding {
        code: "AFS".into(),
        uuid: uuid.clone(),
        shares: vec![ShareBinding {
            id: "1".into(),
            resource: "afs-storage".into(),
            relative_prefix: "share ü".into(),
        }],
    }])
    .unwrap();
    let rules = NativeMutationRules::from_native_settings(Some(true), Some(".*"));
    let writer = Arc::new(
        AfsOwnerWriter::new(
            env.f.access.clone(),
            bindings.clone(),
            AfsIncoming {
                store_code: "AFS".into(),
                store_uuid: uuid.clone(),
                share: "1".into(),
            },
        )
        .unwrap()
        .with_native_rules(rules.clone()),
    );
    let access = NativeTransferAccess::new(NativeTransferDependencies {
        control: env.f.store.clone(),
        pool: pool.clone(),
        access: env.f.access.clone(),
        publication: env.f.publication.clone(),
        reads: env.reads.clone(),
        afs: writer,
        datasets: DatasetIncoming {
            datastore: "AFS".into(),
            store_uuid: uuid,
            share: "1".into(),
            bindings,
            rules,
        },
        guidance,
    })
    .unwrap();
    (access, pool)
}
fn target(value: Value) -> dto::TransferTarget {
    dto::TransferTarget::from_json(&value.to_string()).unwrap()
}
async fn native_identity(env: &setup::Environment) -> (i64, i64, bool) {
    sqlx::query_as("SELECT (SELECT count(*) FROM data_all),last_value,is_called FROM data_id_seq")
        .fetch_one(&env.f.native)
        .await
        .unwrap()
}

#[tokio::test]
async fn admission_checks_current_native_write_eligibility_without_allocating_or_registering() {
    let env = setup::Environment::new().await;
    let (access, pool) = access(&env, None).await;
    let before = native_identity(&env).await;
    let requested = target(
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null}),
    );
    let selected = access
        .authorize(&env.f.actor, &requested, 1002)
        .await
        .unwrap();
    assert_eq!(selected.resource, "afs-storage");
    assert_eq!(selected.owner.id, env.owner);
    assert_eq!(
        access
            .authorize("unknown", &requested, 1002)
            .await
            .unwrap_err(),
        Error::NotFound
    );
    assert_eq!(
        access
            .authorize(&env.f.observer, &requested, 1002)
            .await
            .unwrap_err(),
        Error::NotFound
    );
    sqlx::query(
        "UPDATE samples_all SET immutable_data_timestamp=current_timestamp WHERE perm_id=$1",
    )
    .bind(&env.owner)
    .execute(&env.f.native)
    .await
    .unwrap();
    assert_eq!(
        access
            .authorize(&env.f.actor, &requested, 1002)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    sqlx::query("UPDATE samples_all SET immutable_data_timestamp=NULL,frozen=true,frozen_for_data=true WHERE perm_id=$1").bind(&env.owner).execute(&env.f.native).await.unwrap();
    assert_eq!(
        access
            .authorize(&env.f.actor, &requested, 1002)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    sqlx::query("UPDATE samples_all SET frozen=false,frozen_for_data=false WHERE perm_id=$1")
        .bind(&env.owner)
        .execute(&env.f.native)
        .await
        .unwrap();
    let code:String=sqlx::query_scalar("SELECT code FROM data_set_types t WHERE NOT t.is_managed_internally AND NOT EXISTS(SELECT 1 FROM data_set_type_property_types a WHERE a.dsty_id=t.id) ORDER BY t.id LIMIT 1").fetch_one(&env.f.native).await.unwrap();
    let dataset = target(
        json!({"kind":"dataset_registration","owner":{"kind":"objects","id":env.owner},"type_code":code,"properties":{}}),
    );
    assert_eq!(
        access
            .authorize(&env.f.actor, &dataset, 1002)
            .await
            .unwrap()
            .resource,
        "afs-storage"
    );
    assert_eq!(native_identity(&env).await, before);
    drop(access);
    pool.close().await;
    env.close().await;
}

#[tokio::test]
async fn staging_rejects_missing_process_requirements_and_retains_no_submission_binding() {
    let env = setup::Environment::new().await;
    let owner:String=sqlx::query_scalar("SELECT e.perm_id FROM experiments_all e JOIN experiment_types t ON t.id=e.exty_id WHERE e.del_id IS NULL AND NOT e.frozen_for_data AND NOT t.is_managed_internally ORDER BY e.id LIMIT 1").fetch_one(&env.f.native).await.unwrap();
    let (guide, context) = Box::pin(guidance::setup(&env.f, &owner)).await;
    let (access, pool) = access(&env, Some(guide)).await;
    let mut value = json!({"kind":"dataset_registration","owner":{"kind":"collections","id":owner},"type_code":"QUALITY_SPECIMEN","properties":{},"process_context":context});
    assert_eq!(
        access
            .authorize(&env.f.actor, &target(value.clone()), 1002)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    value["properties"] = json!({"QUALITY_SCORE":{"kind":"integer","value":"7"}});
    assert_eq!(
        access
            .authorize(&env.f.actor, &target(value), 1002)
            .await
            .unwrap()
            .owner
            .id,
        owner
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM openmis_control.process_submission_intent")
            .fetch_one(&env.f.admin)
            .await
            .unwrap();
    assert_eq!(count, 0);
    drop(access);
    pool.close().await;
    env.close().await;
}

#[tokio::test]
async fn mutable_file_staging_rechecks_replacement_revision_while_status_only_requires_read_access()
{
    let env = setup::Environment::new().await;
    let value =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request, upload) = env
        .upload("native-access", value, &[("file", b"initial bytes")])
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let id = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap()[0]
        .id
        .clone();
    let resolved = env.reads.resolve(&env.f.actor, 1002, &id).await.unwrap();
    let value = json!({"kind":"entity_file_replacement","file_id":id,"expected_revision":resolved.entry.revision});
    let (access, pool) = access(&env, None).await;
    assert_eq!(
        access
            .authorize(&env.f.actor, &target(value.clone()), 1002)
            .await
            .unwrap()
            .owner
            .id,
        env.owner
    );
    fs::write(
        env.storage
            .committed_root
            .join(resolved.view.owner.location.unwrap().relative_directory)
            .join("file"),
        b"changed after selection",
    )
    .unwrap();
    assert_eq!(
        access
            .authorize(&env.f.actor, &target(value), 1002)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    let committed = env
        .f
        .store
        .transfer(&env.f.actor, &transfer.id)
        .await
        .unwrap();
    access
        .check_visibility(&env.f.actor, &committed, 1002)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE samples_all SET immutable_data_timestamp=current_timestamp WHERE perm_id=$1",
    )
    .bind(&env.owner)
    .execute(&env.f.native)
    .await
    .unwrap();
    access
        .check_visibility(&env.f.actor, &committed, 1002)
        .await
        .unwrap();
    drop(access);
    pool.close().await;
    env.close().await;
}
