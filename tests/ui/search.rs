use super::*;
use openmis_contracts::values::{Nullable, Presence};
use openmis_ui::{
    forms::model::{Field, Input, InputMode},
    search::{Navigation, Readiness, View, predicate},
};
use serde_json::json;

#[test]
fn search_context_retains_typed_filters_paging_selection_and_one_previous_record() {
    assert_eq!(Route::parse("/records"), Route::Records);
    let mut view = View {
        query: "measurement ü".into(),
        type_code: "SPECIMEN".into(),
        location: "space:LAB".into(),
        cursor: Some("opaque/ü".into()),
        selected: Some(dto::EntityRef {
            kind: dto::EntityKind::Objects,
            id: dto::Id("sample:two".into()),
        }),
        ..Default::default()
    };
    let input=dto::FilterExpression::from_json(&json!({"kind":"predicate","field":"property:SCORE","operator":"gte","value":{"kind":"integer","value":"9007199254740993"}}).to_string()).unwrap();
    view.filters.push(input);
    let url = view.url().unwrap();
    let restored = View::from_query(url.split_once('?').unwrap().1).unwrap();
    assert_eq!(restored, view);
    let selected = dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("sample:two".into()),
    };
    let link = view.record_link(&selected).unwrap();
    let nav = Navigation::from_query(link.split_once('?').unwrap().1).unwrap();
    assert_eq!(nav.results, Some(view.clone()));
    assert!(nav.previous.is_none());
    let other = dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("related/ü".into()),
    };
    let child = nav.link(&other, &selected).unwrap();
    let child_nav = Navigation::from_query(child.split_once('?').unwrap().1).unwrap();
    assert_eq!(child_nav.results, Some(view.clone()));
    assert_eq!(child_nav.previous, Some(selected.clone()));
    assert_eq!(child_nav.origin_link(&other).unwrap(), Some(link));
    assert_eq!(child_nav.origin_link(&selected).unwrap(), None);
    assert!(
        child_nav
            .previous_link()
            .unwrap()
            .unwrap()
            .starts_with("/records/objects/id/")
    );
    assert_eq!(child_nav.results.unwrap().url().unwrap(), url);
    for input in [
        "view=%",
        "view={}&view={}",
        "view=https%3A%2F%2Fother.invalid",
        "from_kind=objects&from_id=x&redirect=elsewhere",
    ] {
        assert!(Navigation::from_query(input).is_err());
    }
}
#[test]
fn property_search_derives_types_and_preserves_numbers_arrays_and_null_distinctions() {
    let definition = |datatype: &str| {
        dto::PropertyDefinition::from_json(&json!({"code":"SCORE","datatype":datatype,"label":"Measurement score","description":"Measured value","multivalued":false,"native_metadata":"{}"}).to_string()).unwrap()
    };
    let field = Field::search(&definition("INTEGER")).unwrap();
    let input = Input {
        mode: InputMode::Value,
        text: "9007199254740993".into(),
        ..Default::default()
    };
    let filter = predicate(
        "property:SCORE",
        "gte",
        Some(field.search_value(&input).unwrap()),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(filter).unwrap()["value"]["value"],
        "9007199254740993"
    );
    let mut invalid = input.clone();
    invalid.text = "1.5".into();
    assert!(field.search_value(&invalid).is_err());
    let array = Field::search(&definition("ARRAY_REAL")).unwrap();
    let empty = Input {
        mode: InputMode::Value,
        ..Default::default()
    };
    assert_eq!(
        serde_json::to_value(array.search_value(&empty).unwrap()).unwrap()["values"],
        json!([])
    );
    assert!(predicate("property:SCORE", "is_null", None).is_ok());
    assert!(
        predicate(
            "property:SCORE",
            "is_null",
            Some(field.search_value(&input).unwrap())
        )
        .is_err()
    );
    assert!(
        predicate(
            "hidden_sql_field",
            "eq",
            Some(field.search_value(&input).unwrap())
        )
        .is_err()
    );
}
#[test]
fn incomplete_index_states_never_present_empty_results_as_complete() {
    let page = |status| dto::PageInfo {
        next_cursor: Nullable::Null,
        has_more: false,
        index_status: status,
        index_generation: Presence::Missing,
    };
    assert_eq!(
        Readiness::from_page(&page(Presence::Missing)),
        Readiness::Unknown
    );
    assert_eq!(
        Readiness::from_page(&page(Presence::Present(
            dto::PageInfoIndexStatus::Rebuilding
        ))),
        Readiness::Rebuilding
    );
    assert!(!Readiness::Rebuilding.complete());
    assert!(!Readiness::Unavailable.complete());
    assert!(Readiness::Ready.complete());
}
#[tokio::test]
async fn search_transport_uses_public_read_only_post_and_retains_exact_page_query() {
    let fixture=Arc::new(Fixture{requests:Mutex::new(vec![]),responses:Mutex::new(VecDeque::from([HttpResponse{status:200,headers:BTreeMap::new(),body:r#"{"items":[],"page":{"next_cursor":null,"has_more":false,"index_status":"ready","index_generation":"generation"}}"#.into()}]))});
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    let view = View {
        query: "µ & measurement".into(),
        cursor: Some("page/2".into()),
        ..Default::default()
    };
    let request = view.request().unwrap();
    client.search_entities(&request).await.unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].method, "POST");
    let contract: serde_json::Value = serde_json::from_str(include_str!(
        "../../specs/001-openmis-foundation/contracts/openapi.json"
    ))
    .unwrap();
    let paths = contract["paths"].as_object().unwrap();
    let public_paths = paths
        .iter()
        .filter(|(_, methods)| methods["post"]["operationId"] == "search_entities")
        .map(|(path, _)| path)
        .collect::<Vec<_>>();
    assert_eq!(public_paths.len(), 1);
    assert!(
        requests[0]
            .url
            .ends_with(&format!("/relocated/api/v1{}", public_paths[0]))
    );
    assert_eq!(
        dto::SearchRequest::from_json(requests[0].body.as_ref().unwrap()).unwrap(),
        request
    );
    assert!(!requests[0].headers.contains_key("idempotency-key"));
}

#[test]
fn search_labels_are_readable_and_oversized_context_is_rejected() {
    use openmis_ui::search::filter_label;
    let input=dto::FilterExpression::from_json(&json!({"kind":"predicate","field":"property:SCORE","operator":"eq","value":{"kind":"array","element_kind":"integer","values":[{"kind":"integer","value":"9007199254740993"},null]}}).to_string()).unwrap();
    assert_eq!(
        filter_label(&input),
        "SCORE · equals · [9007199254740993, null]"
    );
    let mut view = View::default();
    view.filters.push(
        predicate(
            "property:NOTES",
            "eq",
            Some(dto::PropertyValue::Variant1(dto::ScalarValue::Text {
                value: "x".repeat(8192),
            })),
        )
        .unwrap(),
    );
    assert!(view.url().is_err());
    let target = dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("sample".into()),
    };
    assert!(view.record_link(&target).is_err());
    let navigation = Navigation {
        results: Some(view),
        previous: None,
    };
    assert!(navigation.link(&target, &target).is_err());
}
