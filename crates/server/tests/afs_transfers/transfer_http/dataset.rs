use super::*;
use openmis_compatibility::openbis_7_0::{
    mutations::NativeMutationRules,
    records::ReadSettings,
    storage::{ShareBinding, StoreBinding},
};
use openmis_server::services::{
    native::{MessagesSettings, NativeServices, NativeSettings},
    transfer_publication::{DatasetTransferServices, DatasetTransferSettings, PathinfoSettings},
};

pub(super) async fn worker(
    env: &setup::Environment,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
) -> DatasetTransferServices {
    let uuid: String = sqlx::query_scalar("SELECT uuid FROM data_stores WHERE code='AFS'")
        .fetch_one(&env.f.native)
        .await
        .unwrap();
    let native = NativeServices::new(
        env.f.native.clone(),
        env.f.access.clone(),
        env.f.publication.clone(),
        NativeSettings {
            main_resource: "model-native".into(),
            messages: Some(MessagesSettings {
                resource: "afs-messages".into(),
                identity: env.aux[0].identity.clone(),
                pool: env.aux[0].pool.clone(),
            }),
            default_datastore: Some("AFS".into()),
            rules: NativeMutationRules::from_native_settings(Some(true), Some(".*")),
            reads: ReadSettings {
                max_page_size: 100,
                max_scan: 4096,
                max_native_bytes: 8_388_608,
                deadline: Duration::from_secs(10),
            },
        },
    )
    .unwrap();
    DatasetTransferServices::new(
        env.f.store.clone(),
        native,
        DatasetTransferSettings {
            pathinfo: PathinfoSettings {
                resource: "afs-pathinfo".into(),
                identity: env.aux[1].identity.clone(),
                pool: env.aux[1].pool.clone(),
            },
            bindings: StoreBindings::new(vec![StoreBinding {
                code: "AFS".into(),
                uuid: uuid.clone(),
                shares: vec![ShareBinding {
                    id: "1".into(),
                    resource: "afs-storage".into(),
                    relative_prefix: "share ü".into(),
                }],
            }])
            .unwrap(),
            datastore: "AFS".into(),
            store_uuid: uuid,
            share: "1".into(),
            max_tree_entries: 64,
            max_tree_bytes: 65536,
            max_concurrent_staging: 2,
            staging_deadline: Duration::from_secs(30),
        },
        env.driver.clone(),
        clock,
    )
    .await
    .unwrap()
}
pub(super) async fn exercise(http: &Http, env: &setup::Environment) {
    let code:String=sqlx::query_scalar("SELECT code FROM data_set_types t WHERE NOT t.is_managed_internally AND NOT EXISTS(SELECT 1 FROM data_set_type_property_types a WHERE a.dsty_id=t.id) ORDER BY t.id LIMIT 1").fetch_one(&env.f.native).await.unwrap();
    let input = json!({"target":{"kind":"dataset_registration","owner":{"kind":"objects","id":env.owner},"type_code":code,"properties":{}},"files":[{"file_key":"data","logical_path":"raw ü/data.bin","size_bytes":"7"},{"file_key":"empty","logical_path":"empty","size_bytes":"0"}]});
    let (transfer, _) = http.create("transfer-http-dataset-create", &input).await;
    let id = transfer["id"].as_str().unwrap();
    let response = streaming::put(
        &http.app,
        &http.token,
        (id, "0"),
        b"dataset".to_vec(),
        Some(7),
        &digest(b"dataset"),
        &[],
    )
    .await;
    assert_eq!(response.0, 204, "{}", response.1);
    let result=http.finalize(env,&transfer,json!([{"file_key":"data","sha256":digest(b"dataset")},{"file_key":"empty","sha256":digest(b"")}]),"transfer-http-dataset-final").await;
    assert_eq!(result["published_resources"].as_array().unwrap().len(), 1);
    assert_eq!(result["published_resources"][0]["kind"], "dataset");
    let path = format!("/api/v1/transfers/{id}");
    let status = support::send(&http.app, &http.token, "GET", &path, None, &[]).await;
    assert_eq!(status.0, 200, "{}", status.2);
    assert_eq!(status.2, result);
    assert_eq!(
        http.create("transfer-http-dataset-create", &input).await.0,
        transfer
    );
}
