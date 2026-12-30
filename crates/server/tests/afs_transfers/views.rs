//! T104 public file views over native upload results.
use super::model_fixture as fixture;
use super::*;
#[path = "../model_http/support.rs"]
#[allow(
    dead_code,
    reason = "Shared HTTP fixture includes unrelated management helpers."
)]
pub(super) mod support;
use openmis_compatibility::openbis_7_0::storage::StorageError;
use openmis_contracts::{dto, values::Nullable};
use openmis_domain::entities::mutations::RecordClass;
use openmis_server::services::{
    entity_files::{EntityFileServices, FileBrowse},
    records::PageRequest,
};

fn page(parent: Option<String>, cursor: Option<String>) -> FileBrowse {
    FileBrowse {
        parent_id: parent,
        trashed: false,
        page: PageRequest { limit: 1, cursor },
    }
}
#[tokio::test]
async fn public_file_views_discover_native_ids_and_bind_cursors_to_the_authorized_view() {
    let env = setup::Environment::new().await;
    let owner = Owner {
        kind: RecordClass::Object,
        id: env.owner.clone(),
    };
    let service = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
    let empty = service
        .list(&env.f.actor, 1000, &owner, page(None, None))
        .await
        .unwrap();
    assert!(empty.value.items.is_empty());
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request, upload) = env
        .upload(
            "public-view",
            target,
            &[("folder ü/a.txt", b"one"), ("z.txt", b"two")],
        )
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    let proof = env.execute(request, mutation, false, &transfer).await;
    env.f.publication.publish(proof).await.unwrap();
    let first = service
        .list(&env.f.actor, 1002, &owner, page(None, None))
        .await
        .unwrap();
    assert_eq!(first.value.items.len(), 1);
    let folder = &first.value.items[0];
    assert_eq!(folder.kind, dto::EntityFileKind::Directory);
    assert_eq!(folder.name, "folder ü");
    assert_eq!(folder.parent_id, Nullable::Null);
    let Nullable::Value(cursor) = first.value.page.next_cursor else {
        panic!("second page")
    };
    let tail = service
        .list(&env.f.actor, 1002, &owner, page(None, Some(cursor.clone())))
        .await
        .unwrap();
    assert_eq!(tail.value.items[0].name, "z.txt");
    assert!(!tail.value.page.has_more);
    let children = service
        .list(
            &env.f.actor,
            1002,
            &owner,
            page(Some(folder.id.0.clone()), None),
        )
        .await
        .unwrap();
    assert_eq!(children.value.items[0].name, "a.txt");
    let detail = service
        .get(&env.f.actor, 1002, &children.value.items[0].id.0)
        .await
        .unwrap();
    assert_eq!(detail.value, children.value.items[0]);
    let verified = env
        .reads
        .resolve(&env.f.actor, 1002, &detail.value.id.0)
        .await
        .unwrap();
    assert_eq!(verified.entry.revision, detail.revision);
    assert!(detail.value.description.is_missing());
    assert!(detail.value.annotation_modified.is_missing());
    let (mut state, _queue, admin, observer, _provider) =
        support::state_with_limits(&env.f, 65536, 30).await;
    openmis_server::http::ServiceState::attach_entity_files(&mut state, service).unwrap();
    let http = openmis_server::http::app(state);
    let route = format!("/api/v1/entities/objects/{}/files?limit=1", env.owner);
    assert_eq!(
        support::send(&http, "", "GET", &route, None, &[]).await.0,
        401
    );
    let (status, headers, body) = support::send(&http, &admin, "GET", &route, None, &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body["items"][0]["id"], folder.id.0);
    assert_eq!(
        support::send(&http, &observer, "GET", &route, None, &[])
            .await
            .0,
        200
    );
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee::text=$1")
        .bind(&env.f.observer)
        .execute(&env.f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id::text=$1")
        .bind(&env.f.observer)
        .execute(&env.f.native)
        .await
        .unwrap();
    assert!(
        env.f
            .access
            .current(&env.f.observer)
            .await
            .unwrap()
            .unwrap()
            .grants
            .is_empty()
    );
    assert_eq!(
        support::send(&http, &observer, "GET", &route, None, &[])
            .await
            .0,
        404
    );
    assert_eq!(
        support::send(
            &http,
            &admin,
            "GET",
            &format!("{route}&state=unknown"),
            None,
            &[]
        )
        .await
        .0,
        400
    );
    let detail_route = format!("/api/v1/entity-files/{}", detail.value.id.0);
    let (status, headers, body) =
        support::send(&http, &admin, "GET", &detail_route, None, &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["etag"], format!("\"{}\"", detail.revision));
    let service = EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap();
    assert_eq!(
        children.value.items[0].parent_id,
        Nullable::Value(folder.id.clone())
    );
    assert!(matches!(
        service
            .list("unknown", 1002, &owner, page(None, None))
            .await,
        Err(StorageError::NotFound)
    ));
    assert!(
        service
            .list(
                &env.f.actor,
                1002,
                &owner,
                page(Some(folder.id.0.clone()), Some(cursor))
            )
            .await
            .is_err()
    );
    let again = service
        .list(&env.f.actor, 1002, &owner, page(None, None))
        .await
        .unwrap();
    assert_eq!(again.value.items[0].id, folder.id);
    let Nullable::Value(cursor) = again.value.page.next_cursor else {
        panic!("cursor")
    };
    let view = env.reads.observe(&env.f.actor, 1002, &owner).await.unwrap();
    let location = view.owner.location.unwrap();
    fs::write(
        env.storage
            .committed_root
            .join(location.relative_directory)
            .join("z.txt"),
        b"changed bytes",
    )
    .unwrap();
    assert!(matches!(
        service
            .list(&env.f.actor, 1002, &owner, page(None, Some(cursor)))
            .await,
        Err(StorageError::StaleCursor)
    ));
    // A sibling edit invalidates owner pagination, but cannot invalidate this
    // file's own mutation precondition. A recursive directory does cover children.
    let unaffected = service
        .get(&env.f.actor, 1002, &detail.value.id.0)
        .await
        .unwrap();
    assert_eq!(unaffected.revision, detail.revision);
    let directory_before = service.get(&env.f.actor, 1002, &folder.id.0).await.unwrap();
    let view = env
        .reads
        .owner_view(&env.f.actor, 1002, &owner)
        .await
        .unwrap();
    fs::write(
        env.storage
            .committed_root
            .join(&view.owner.location.unwrap().relative_directory)
            .join("folder ü/a.txt"),
        b"new child bytes",
    )
    .unwrap();
    let directory_after = service.get(&env.f.actor, 1002, &folder.id.0).await.unwrap();
    assert_ne!(directory_before.revision, directory_after.revision);
    drop(service);
    drop(http);
    env.close().await;
}
