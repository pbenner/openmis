use super::*;
use openmis_contracts::values::Presence;
use serde_json::json;

fn file_client(responses: Vec<HttpResponse>) -> (Client, Arc<Fixture>) {
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(responses.into()),
    });
    (
        Client::new(endpoint("/relocated/api/v1/"), fixture.clone()),
        fixture,
    )
}
fn response(body: serde_json::Value, revision: Option<&str>, status: u16) -> HttpResponse {
    HttpResponse {
        status,
        headers: revision
            .map(|r| BTreeMap::from([("etag".into(), format!("\"{r}\""))]))
            .unwrap_or_default(),
        body: body.to_string(),
    }
}
fn owner() -> dto::EntityRef {
    dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("owner/ü".into()),
    }
}
fn receipt(operation: &str) -> serde_json::Value {
    json!({"id":"operation-one","revision":"operation:1","operation_id":operation,"state":"queued","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":true})
}
#[tokio::test]
async fn file_lists_bind_owner_folder_state_page_and_require_strong_revision() {
    let page = json!({"items":[],"page":{"has_more":false,"next_cursor":null}});
    let (client, fixture) = file_client(vec![
        response(page.clone(), Some("owner:1"), 200),
        response(page, None, 200),
    ]);
    let result = client
        .list_entity_files(&owner(), Some("directory/ü"), true, Some("cursor&two"))
        .await
        .unwrap();
    assert_eq!(result.revision, "owner:1");
    assert!(
        client
            .list_entity_files(&owner(), None, false, None)
            .await
            .is_err()
    );
    let requests = fixture.requests.lock().unwrap();
    let url = url::Url::parse(&requests[0].url).unwrap();
    assert_eq!(
        url.path(),
        "/relocated/api/v1/entities/objects/owner%2F%C3%BC/files"
    );
    let query = url.query_pairs().collect::<BTreeMap<_, _>>();
    assert_eq!(query.get("parent_id").unwrap(), "directory/ü");
    assert_eq!(query.get("state").unwrap(), "trashed");
    assert_eq!(query.get("cursor").unwrap(), "cursor&two");
    assert_eq!(query.get("limit").unwrap(), "25");
}
#[tokio::test]
async fn snapshot_retirement_and_file_deletions_send_empty_bodies_with_exact_revisions() {
    let (client, fixture) = file_client(vec![
        response(receipt("delete_snapshot"), None, 202),
        response(receipt("trash_entity_file"), None, 202),
        response(receipt("purge_entity_file"), None, 202),
    ]);
    let key = "stable-file-request-key";
    client
        .delete_snapshot("snapshot/one", key, "snapshot:2")
        .await
        .unwrap();
    client
        .trash_entity_file("file/one", key, "file:3")
        .await
        .unwrap();
    client
        .purge_entity_file("file/one", key, "file:4")
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    for (r, revision) in requests.iter().zip(["snapshot:2", "file:3", "file:4"]) {
        assert_eq!(r.method, "DELETE");
        assert!(r.body.is_none());
        assert!(!r.headers.contains_key("content-type"));
        assert_eq!(r.headers["if-match"], format!("\"{revision}\""));
        assert_eq!(r.headers["idempotency-key"], key);
    }
    assert!(requests[0].url.ends_with("/snapshots/snapshot%2Fone"));
    assert!(requests[2].url.ends_with("/entity-files/file%2Fone/trash"));
}
#[tokio::test]
async fn snapshot_creation_uses_owner_inventory_revision_and_annotation_keeps_exact_json() {
    let (client, fixture) = file_client(vec![
        response(receipt("create_snapshot"), None, 202),
        response(receipt("update_entity_file"), None, 202),
    ]);
    let key = "stable-file-request-key";
    client
        .create_snapshot(
            &owner(),
            key,
            "owner:2",
            &dto::CreateSnapshotRequest {
                label: "Before measurement ü".into(),
            },
        )
        .await
        .unwrap();
    client
        .update_entity_file(
            "file",
            key,
            "file:2",
            &dto::UpdateEntityFileRequest {
                description: Presence::Present(String::new()),
                metadata: Presence::Present(dto::JsonText("{\"n\":9007199254740993}".into())),
            },
        )
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].headers["if-match"], "\"owner:2\"");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(requests[1].body.as_ref().unwrap()).unwrap(),
        json!({"description":"","metadata":"{\"n\":9007199254740993}"})
    );
}
#[test]
fn dataset_availability_cannot_turn_missing_storage_or_index_into_empty_success() {
    use openmis_ui::files::DatasetState;
    for (availability, index, state) in [
        ("available", true, DatasetState::Available),
        ("available", false, DatasetState::IndexUnavailable),
        ("archived", true, DatasetState::Archived),
        ("unavailable", false, DatasetState::Unavailable),
        ("external", true, DatasetState::External),
        ("container", true, DatasetState::Container),
    ] {
        let storage = dto::DatasetStorageView::from_json(
            &json!({"availability":availability,"index_available":index,"native_metadata":"{}"})
                .to_string(),
        )
        .unwrap();
        assert_eq!(
            DatasetState::from_storage(&Presence::Present(storage)),
            state
        );
        assert_eq!(state.complete(), availability == "available" && index);
    }
    assert_eq!(
        DatasetState::from_storage(&Presence::Missing),
        DatasetState::Unknown
    );
    assert!(!DatasetState::Unknown.complete());
}
