use openmis_contracts::{Wire, dto};
use openmis_ui::{models, state::Route};
use serde_json::json;
fn preview() -> dto::ModelPreview {
    dto::ModelPreview::from_json(&json!({"id":"preview/ü","revision":"preview:1","bundle_revision":"bundle:1","current_model_revision":"native:1","expires_at":"2026-12-29T12:00:00Z","changes":[],"blockers":[],"can_apply":true,"source":{"kind":"catalog_release","schema_release_id":"release-one"}}).to_string()).unwrap()
}
#[test]
fn activation_requires_an_unblocked_current_unexpired_preview() {
    assert_eq!(
        models::definition_label("/definitions/assignment/object~1TYPE/PROP~0X"),
        "Property assignment: object/TYPE · PROP~X"
    );
    let mut p = preview();
    assert!(models::can_apply(&p, true, false, Some(200.0), 100.0));
    assert!(!models::can_apply(&p, true, false, Some(100.0), 100.0));
    assert!(!models::can_apply(&p, true, false, None, 100.0));
    assert!(!models::can_apply(&p, false, false, Some(200.0), 100.0));
    assert!(!models::can_apply(&p, true, true, Some(200.0), 100.0));
    p.blockers.push(dto::FieldError {
        path: "/definitions/object/X".into(),
        code: "source_review_unavailable".into(),
        message: "Verify current source review.".into(),
    });
    assert!(!models::can_apply(&p, true, false, Some(200.0), 100.0));
    assert_eq!(
        Route::parse(&models::preview_link(&p.id.0)),
        Route::ModelPreview(p.id.0)
    );
    assert_eq!(
        Route::parse(&models::link("model/a")),
        Route::Model("model/a".into())
    );
}

#[tokio::test]
async fn activation_transport_binds_preview_etag_native_revision_and_source_bundle() {
    use super::*;
    use openmis_contracts::values::Presence;
    use openmis_ui::transport::ResponseBudget;
    let receipt = r#"{"id":"op-one","revision":"1","operation_id":"apply_model_preview","state":"queued","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":true}"#;
    let bundle = dto::ModelBundle(catalog_tests::release().bundle.0);
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 202,
                headers: BTreeMap::new(),
                body: receipt.into(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: format!(
                    "{}{}",
                    " ".repeat(ResponseBudget::Ordinary.max_bytes() + 1),
                    bundle.to_json().unwrap()
                ),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: format!(
                    "{}{{\"items\":[],\"page\":{{\"has_more\":false,\"next_cursor\":null}}}}",
                    " ".repeat(ResponseBudget::Ordinary.max_bytes() + 1)
                ),
            },
        ])),
    });
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    let input = dto::ApplyModelPreviewRequest {
        expected_model_revision: dto::Revision("native:exact".into()),
        bundle_revision: "bundle:exact".into(),
    };
    let operation = client
        .apply_model_preview(
            "preview/ü",
            "stable-activation-key",
            "preview:audit:1",
            &input,
        )
        .await
        .unwrap();
    assert!(matches!(operation.result, Presence::Missing));
    assert_eq!(client.export_model_bundle("model/ü").await.unwrap(), bundle);
    client
        .list_model_applications(Some("model/ü"), Some("cursor/+ ü"))
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].headers["if-match"], "\"preview:audit:1\"");
    assert_eq!(
        requests[0].headers["idempotency-key"],
        "stable-activation-key"
    );
    assert!(
        requests[0]
            .url
            .ends_with("model-previews/preview%2F%C3%BC/apply")
    );
    assert_eq!(
        requests[0].body.as_deref(),
        Some(input.to_json().unwrap().as_str())
    );
    assert_eq!(requests[1].response_budget, ResponseBudget::CatalogRelease);
    assert_eq!(
        requests[2].response_budget,
        ResponseBudget::ModelApplications
    );
    assert!(
        requests[2]
            .url
            .contains("model_id=model%2F%C3%BC&cursor=cursor%2F%2B+%C3%BC")
    );
}
