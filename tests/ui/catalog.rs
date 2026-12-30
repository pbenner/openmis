use super::*;
use openmis_ui::{
    catalog::{CatalogIndex, Category, Focus, Selection, source_link},
    transport::ResponseBudget,
};
use serde_json::{Value, json};

pub(super) fn release() -> dto::SchemaCatalogRelease {
    let bundle: Value = serde_json::from_str(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    dto::SchemaCatalogRelease::from_json(&json!({"entry":{
        "id":"release/ü", "provider":"Fixture", "package_id":bundle["package"]["id"],
        "generation":bundle["package"]["generation"], "version":bundle["package"]["version"],
        "source_repository":bundle["provenance"]["sourceUri"],"source_revision":"fixture-source-1",
        "content_digest":"a".repeat(64),"authority_ids":["maintainers"],"approval_basis":"upstream_release",
        "availability":"available","required_capabilities":bundle["requiredCapabilities"],"proposal_id":null
    },"bundle":bundle}).to_string()).unwrap()
}

#[tokio::test]
async fn catalog_artifact_budget_is_operation_scoped_and_complete_json_is_validated() {
    let content = release().to_json().unwrap();
    let page = r#"{"items":[],"page":{"has_more":false,"next_cursor":null}}"#;
    let oversized = " ".repeat(ResponseBudget::Ordinary.max_bytes() + 1);
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: format!("{oversized}{content}"),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: page.into(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized,
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: "{\"entry\":{},\"bundle\":{}}".into(),
            },
        ])),
    });
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    assert_eq!(
        client.get_schema_release("release/ü").await.unwrap(),
        release()
    );
    client
        .list_schema_catalog(Some("cursor+opaque/ ü"))
        .await
        .unwrap();
    assert_eq!(
        client.list_schema_catalog(None).await.unwrap_err().code(),
        "response_too_large"
    );
    assert_eq!(
        client
            .get_schema_release("release/ü")
            .await
            .unwrap_err()
            .code(),
        "invalid_server_response"
    );
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].response_budget, ResponseBudget::CatalogRelease);
    assert_eq!(requests[1].response_budget, ResponseBudget::Ordinary);
    assert!(
        requests
            .iter()
            .all(|request| request.method == "GET" && request.body.is_none())
    );
    assert!(requests[0].url.ends_with("schema-catalog/release%2F%C3%BC"));
    let url = url::Url::parse(&requests[1].url).unwrap();
    assert_eq!(
        url.query_pairs().collect::<BTreeMap<_, _>>()["cursor"],
        "cursor+opaque/ ü"
    );
}

#[test]
fn inspector_preserves_source_fields_and_resolves_exact_typed_bindings() {
    let release = Arc::new(release());
    let index = CatalogIndex::new(release.clone());
    for category in Category::ALL {
        let expected = serde_json::to_value(&release.bundle).unwrap();
        let source = expected["definitions"][category.id()].as_array().unwrap();
        assert_eq!(index.count(category), source.len());
        for (i, expected) in source.iter().enumerate() {
            let selection = Selection { category, index: i };
            assert_eq!(
                serde_json::from_str::<Value>(&index.json(selection).unwrap()).unwrap(),
                *expected
            );
            assert!(index.inspect(selection).is_some());
        }
        assert!(
            index
                .inspect(Selection {
                    category,
                    index: usize::MAX
                })
                .is_none()
        );
    }
    let t = &release.bundle.0.definitions.entity_types[0];
    let assigned = index.window(
        Category::Assignments,
        "",
        Some(&Focus::Assignments(t.r#ref.clone())),
        0,
    );
    assert_eq!(assigned.total, 2);
    let mut foreign = t.r#ref.clone();
    foreign.namespace.0.push_str("-other");
    assert_eq!(
        index
            .window(
                Category::Assignments,
                "",
                Some(&Focus::Assignments(foreign)),
                0
            )
            .total,
        0
    );
    assert_eq!(
        index
            .window(Category::Properties, "quality_score", None, 0)
            .total,
        1
    );
    let score = index
        .window(Category::Properties, "QUALITY_SCORE", None, 0)
        .rows[0]
        .selection;
    assert!(
        index
            .inspect(score)
            .unwrap()
            .fields
            .iter()
            .any(|(label, value)| label == "Data type" && value == "INTEGER")
    );
    assert_eq!(
        index
            .window(Category::Properties, "QUALITY_SCORE", None, usize::MAX)
            .offset,
        0
    );
}

#[test]
fn paging_limits_rendered_rows_without_losing_source_positions_or_null_values() {
    let mut release = release();
    let terms = &mut release.bundle.0.definitions.vocabulary_terms;
    let seed = terms[0].clone();
    terms.clear();
    for i in 0..57 {
        let mut term = seed.clone();
        term.ordinal = openmis_contracts::values::Nullable::Null;
        term.code.0 = format!("TERM_{i:03}");
        terms.push(term);
    }
    let index = CatalogIndex::new(Arc::new(release));
    let first = index.window(Category::Terms, "", None, 0);
    assert_eq!(first.rows.len(), 25);
    assert_eq!(first.total, 57);
    let last = index.window(Category::Terms, "", None, usize::MAX);
    assert_eq!(last.offset, 50);
    assert_eq!(last.rows.len(), 7);
    assert_eq!(last.rows.last().unwrap().title, "TERM_056");
    let selected = last.rows[0].selection;
    assert!(
        index
            .inspect(selected)
            .unwrap()
            .fields
            .iter()
            .any(|(label, value)| label == "Ordinal" && value == "Not set")
    );
    assert!(index.json(selected).unwrap().contains("\"ordinal\": null"));
}

#[test]
fn schema_routes_encode_opaque_identifiers_and_source_links_are_safe() {
    assert_eq!(Route::parse("/schemata"), Route::Schemata);
    assert_eq!(
        Route::parse(&openmis_ui::catalog::release_link("release/ü")),
        Route::Schema("release/ü".into())
    );
    assert_eq!(Route::parse("/schemata/a/b"), Route::NotFound);
    assert_eq!(Route::parse("/schemata/%00"), Route::NotFound);
    assert!(source_link(&release().entry.source_repository).is_some());
    for source in [
        "javascript:alert(1)",
        "//example.invalid/a",
        "https://secret:token@example.invalid/a",
        "data:text/html,test",
    ] {
        assert!(source_link(source).is_none());
    }
}
