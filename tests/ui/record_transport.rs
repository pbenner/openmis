use super::*;
use openmis_ui::transport::records::EntityQuery;
#[tokio::test]
async fn field_choices_use_public_paged_endpoints_and_keep_reference_type_filters() {
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"items":[],"page":{"next_cursor":"next/ü","has_more":true}}"#.into(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"items":[],"page":{"next_cursor":null,"has_more":false}}"#.into(),
            },
        ])),
    });
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    let terms = client.list_vocabulary_terms("VOC/ü", None).await.unwrap();
    assert!(terms.page.has_more);
    client
        .list_entities(
            &dto::EntityKind::Objects,
            EntityQuery {
                cursor: Some("next/ü"),
                query: Some("score & µm"),
                type_code: Some("QUALITY_SPECIMEN"),
                location: None,
            },
        )
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].url,
        "https://research.example/relocated/api/v1/vocabularies/VOC%2F%C3%BC/terms?limit=25"
    );
    let url = url::Url::parse(&requests[1].url).unwrap();
    assert_eq!(url.path(), "/relocated/api/v1/entities/objects");
    assert_eq!(
        url.query_pairs()
            .collect::<BTreeMap<_, _>>()
            .get("type_code")
            .unwrap(),
        "QUALITY_SPECIMEN"
    );
    assert_eq!(
        url.query_pairs()
            .collect::<BTreeMap<_, _>>()
            .get("query")
            .unwrap(),
        "score & µm"
    );
    assert_eq!(
        url.query_pairs()
            .collect::<BTreeMap<_, _>>()
            .get("cursor")
            .unwrap(),
        "next/ü"
    );
}

#[tokio::test]
async fn record_retry_keeps_exact_payload_precondition_and_submission_key() {
    use openmis_contracts::values::Presence;
    let body = r#"{"type":"about:blank","title":"Unavailable","status":503,"detail":"Try again.","code":"temporarily_unavailable","trace_id":"fixture","field_errors":[]}"#;
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 503,
                headers: BTreeMap::new(),
                body: body.into(),
            },
            HttpResponse {
                status: 503,
                headers: BTreeMap::new(),
                body: body.into(),
            },
        ])),
    });
    let client = Client::new(endpoint("/api/v1/"), fixture.clone());
    let input = dto::UpdateEntityRequest::from_json(
        r#"{"properties":{"SCORE":{"kind":"real","value":"1.00000000000000000001"}}}"#,
    )
    .unwrap();
    assert!(matches!(input.code, Presence::Missing));
    for _ in 0..2 {
        assert!(
            client
                .update_entity(
                    &dto::EntityKind::Objects,
                    "id/ü",
                    "same-submission-key",
                    "old:1",
                    &input
                )
                .await
                .is_err()
        );
    }
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].headers["if-match"], "\"old:1\"");
    assert_eq!(
        requests[0].headers["idempotency-key"],
        "same-submission-key"
    );
    assert_eq!(requests[0].headers, requests[1].headers);
    assert_eq!(requests[0].body, requests[1].body);
    assert!(
        requests[0]
            .body
            .as_ref()
            .unwrap()
            .contains("1.00000000000000000001")
    );
}

#[tokio::test]
async fn reference_choice_loading_works_without_unimplemented_server_filters() {
    use serde_json::json;
    let object = |id: &str, kind: &str| json!({"id":id,"kind":"objects","code":id,"revision":"1","type_code":kind,"properties":{},"lifecycle":"active"});
    let fixture=Arc::new(Fixture{requests:Mutex::new(vec![]),responses:Mutex::new(VecDeque::from([
        HttpResponse{status:200,headers:BTreeMap::new(),body:json!({"items":[object("target/ü","TARGET"),object("other","OTHER")],"page":{"next_cursor":"next","has_more":true}}).to_string()},
        HttpResponse{status:200,headers:BTreeMap::new(),body:object("target/ü","TARGET").to_string()},
    ]))});
    let client = Client::new(endpoint("/api/v1/"), fixture.clone());
    let page = openmis_ui::forms::fields::reference_choices(&client, Some("TARGET"), None, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "target/ü");
    assert!(page.page.has_more);
    let page = openmis_ui::forms::fields::reference_choices(
        &client,
        Some("TARGET"),
        Some("target/ü"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert!(!page.page.has_more);
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(
        requests[0].url,
        "https://research.example/api/v1/entities/objects?limit=25"
    );
    assert_eq!(
        requests[1].url,
        "https://research.example/api/v1/entities/objects/target%2F%C3%BC"
    );
}

#[test]
fn record_routes_preserve_opaque_identifiers_and_separate_creation_from_record_ids() {
    use openmis_ui::{records, state::Route};
    let kind = dto::EntityKind::Objects;
    for id in ["new", "create", "id/ü", "with space", "a?b#c"] {
        assert_eq!(
            Route::parse(&records::link(&kind, id)),
            Route::Record {
                kind: "objects".into(),
                id: id.into()
            }
        );
        assert_eq!(
            Route::parse(&records::edit_link(&kind, id)),
            Route::EditRecord {
                kind: "objects".into(),
                id: id.into()
            }
        );
    }
    assert_eq!(
        Route::parse(&records::new_link(&kind)),
        Route::NewRecord {
            kind: "objects".into()
        }
    );
    for path in [
        "/records/unknown/create",
        "/records/objects/id/",
        "/records/objects/id/%00",
        "/records/objects/id/a/b",
        "/records/objects/id/a/edit/extra",
    ] {
        assert_eq!(Route::parse(path), Route::NotFound);
    }
}

#[test]
fn relationship_return_context_cannot_become_an_external_redirect() {
    use openmis_ui::{records, relations};
    let source = dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("id/ü?next=http://example.invalid".into()),
    };
    let href = relations::with_return(&records::link(&dto::EntityKind::Objects, "target"), &source);
    assert_eq!(
        relations::return_link(href.split_once('?').unwrap().1),
        Some(records::link(&source.kind, &source.id.0))
    );
    for query in [
        "next=https://example.invalid",
        "from_kind=objects&from_id=one&from_id=two",
        "from_kind=bad&from_id=one",
        "from_kind=objects&from_id=%00",
    ] {
        assert_eq!(relations::return_link(query), None);
    }
}
