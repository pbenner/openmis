use super::*;
use openmis_compatibility::openbis_7_0::{records::record_resource, relations::RelationReader};
pub async fn run(
    h: &support::Harness,
    pool: &sqlx::PgPool,
    publication: &Publication,
    settings: ReadSettings,
    code: &str,
) {
    let create = |label: &str, kind: &str, input| {
        h.request(
            label,
            "create_entity",
            &format!("records:{kind}"),
            input,
            None,
        )
    };
    let space = h
        .success(create(
            "research-space",
            "spaces",
            json!({"code":format!("{code}_R")}),
        ))
        .await;
    let space_id = space["value"]["id"].as_str().unwrap();
    let project = h
        .success(create(
            "research-project",
            "projects",
            json!({"code":"PROJECT","placement":{"kind":"space","parent_id":space_id}}),
        ))
        .await;
    let project_id = project["value"]["id"].as_str().unwrap();
    let collection=h.success(create("research-collection","collections",json!({"code":"COLLECTION","type_code":"OM_FIXTURE_COLLECTION","placement":{"kind":"project","parent_id":project_id}}))).await;
    let collection_id = collection["value"]["id"].as_str().unwrap();
    let mut objects = Vec::new();
    for label in ["parent", "child"] {
        objects.push(h.success(create(label,"objects",json!({"code":label,"type_code":"OM_FIXTURE_REFERENCE","placement":{"kind":"collection","parent_id":collection_id}}))).await);
    }
    let parent = objects[0]["value"]["id"].as_str().unwrap();
    let child = objects[1]["value"]["id"].as_str().unwrap();
    let relation=h.success(h.request("relation","create_relation","relations",json!({"kind":"parent_child","source":{"kind":"objects","id":parent},"target":{"kind":"objects","id":child}}),None)).await;
    let id = relation["value"]["id"].as_str().unwrap();
    let read = RelationReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        publication.clone(),
        settings,
    )
    .unwrap()
    .detail(&h.actor, 0, id)
    .await
    .unwrap();
    assert_eq!(relation["value"]["revision"], read.revision);
    let deleted = h
        .success(h.request(
            "relation-delete",
            "delete_relation",
            &format!("relation:{id}"),
            json!({}),
            Some(&read.revision),
        ))
        .await;
    assert_eq!(deleted["value"]["target_type"], "relation");
    let dataset = h
        .success(create(
            "dataset",
            "datasets",
            json!({"type_code":"OM_FIXTURE_DATA","placement":{"kind":"object","parent_id":parent}}),
        ))
        .await;
    let dataset_id = dataset["value"]["id"].as_str().unwrap();
    let records = RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        publication.clone(),
        settings,
    )
    .unwrap();
    let record = records
        .detail(&h.actor, 0, RecordKind::Datasets, dataset_id)
        .await
        .unwrap();
    assert_eq!(dataset["value"]["revision"], record.revision());
    let target = record_resource(RecordKind::Datasets, dataset_id);
    let archived = h
        .success(h.request(
            "archive",
            "change_entity_lifecycle",
            &target,
            json!({"action":"archive"}),
            Some(record.revision()),
        ))
        .await;
    assert_eq!(archived["kind"], "entity");
    let record = records
        .detail(&h.actor, 0, RecordKind::Datasets, dataset_id)
        .await
        .unwrap();
    let removed = h
        .success(h.request(
            "dataset-delete",
            "delete_entity",
            &target,
            json!({}),
            Some(record.revision()),
        ))
        .await;
    assert_eq!(removed["value"]["purged"], false);
    let trashed = records
        .detail(&h.actor, 0, RecordKind::Datasets, dataset_id)
        .await
        .unwrap();
    let restored = h
        .success(h.request(
            "dataset-restore",
            "restore_entity",
            &target,
            json!({}),
            Some(trashed.revision()),
        ))
        .await;
    let current = records
        .detail(&h.actor, 0, RecordKind::Datasets, dataset_id)
        .await
        .unwrap();
    assert_eq!(restored["value"]["revision"], current.revision());
    let target = record_resource(RecordKind::Objects, child);
    let child_before = records
        .detail(&h.actor, 0, RecordKind::Objects, child)
        .await
        .unwrap();
    let updated = h
        .success(h.request(
            "object-update",
            "update_entity",
            &target,
            json!({"metadata":"{\"probe\":\"worker\"}"}),
            Some(child_before.revision()),
        ))
        .await;
    let child_after = records
        .detail(&h.actor, 0, RecordKind::Objects, child)
        .await
        .unwrap();
    assert_eq!(updated["value"]["revision"], child_after.revision());
}
