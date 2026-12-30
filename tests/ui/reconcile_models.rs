use super::*;
use openmis_ui::forms::{
    model::{FormModel, InputMode},
    reconcile::{Choice, Key, Review},
    save::{Draft, Intent},
};
#[path = "../forms/fixtures.rs"]
#[allow(dead_code)]
mod fixtures;
fn draft(revision: &str, score: &str) -> Draft {
    let (definition, properties) = fixtures::quality();
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    let record=dto::Entity::from_json(&serde_json::json!({"id":"sample","kind":"objects","code":"S1","revision":revision,"type_code":"QUALITY_SPECIMEN","properties":{"QUALITY_SCORE":{"kind":"integer","value":score}},"placement":{"kind":"space","parent_id":"LAB"},"lifecycle":"active"}).to_string()).unwrap();
    Draft::new(model, Some(record)).unwrap()
}
#[test]
fn reconciliation_requires_explicit_choices_and_a_fresh_revision() {
    let mut local = draft("observed:1", "7");
    let input = local.inputs.get_mut("QUALITY_SCORE").unwrap();
    input.text = "8".into();
    input.mode = InputMode::Value;
    let key = Key::Property("QUALITY_SCORE".into());
    let review = Review::new(
        local,
        draft("newer:2", "9007199254740993"),
        &[key.clone()].into(),
    )
    .unwrap();
    assert!(review.resolve(&BTreeMap::new()).is_err());
    assert_eq!(review.rows[0].latest, "9007199254740993");
    let result = review
        .resolve(&BTreeMap::from([(key.clone(), Choice::Local)]))
        .unwrap();
    let Intent::Update {
        revision, input, ..
    } = result.intent(false).unwrap()
    else {
        panic!("update required")
    };
    assert_eq!(revision, "newer:2");
    assert_eq!(
        serde_json::to_string(&input.properties).unwrap(),
        r#"{"QUALITY_SCORE":{"kind":"integer","value":"8"}}"#
    );
    let result = review
        .resolve(&BTreeMap::from([(key, Choice::Latest)]))
        .unwrap();
    assert!(result.intent(false).is_err());
}
#[test]
fn changed_or_hidden_definitions_and_denied_fields_cannot_retain_local_text() {
    for change in ["hidden", "readonly", "type", "access"] {
        let mut local = draft("old", "7");
        let input = local.inputs.get_mut("QUALITY_SCORE").unwrap();
        input.text = "restricted input".into();
        input.mode = InputMode::Value;
        let mut latest = draft("new", "9");
        let field = latest
            .model
            .fields
            .iter_mut()
            .find(|f| f.code == "QUALITY_SCORE")
            .unwrap();
        match change {
            "hidden" => field.visible = false,
            "readonly" => field.editable = false,
            "type" => field.datatype = "REAL".into(),
            _ => {}
        }
        let allowed = if change == "access" {
            Default::default()
        } else {
            [Key::Property("QUALITY_SCORE".into())].into()
        };
        let review = Review::new(local, latest, &allowed).unwrap();
        assert!(review.discarded && review.rows.is_empty());
        let result = review.resolve(&BTreeMap::new()).unwrap();
        assert_eq!(result.inputs["QUALITY_SCORE"].text, "9");
    }
}

#[tokio::test]
async fn untyped_object_references_require_current_access_before_retention() {
    use openmis_contracts::values::Presence;
    use openmis_ui::forms::reconcile;
    let definition = fixtures::native_type(vec![fixtures::assignment("RELATED", "1", false)]);
    let model = FormModel::derive(
        &definition,
        &[fixtures::property("RELATED", "SAMPLE")],
        None,
    )
    .unwrap();
    let record = draft("observed", "7").original.unwrap();
    let mut local = Draft::new(model.clone(), Some(record.clone())).unwrap();
    local.placement = None;
    local.inputs.get_mut("RELATED").unwrap().mode = InputMode::Value;
    local.inputs.get_mut("RELATED").unwrap().text = "private/target".into();
    let latest = Draft::new(model, Some(record)).unwrap();
    let body=serde_json::json!({"type":"about:blank","title":"Unavailable","status":404,"detail":"Unavailable","code":"not_found","trace_id":"fixture","field_errors":[]}).to_string();
    let transport = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([HttpResponse {
            status: 404,
            headers: BTreeMap::new(),
            body,
        }])),
    });
    let client = Client::new(endpoint("/api/v1/"), transport.clone());
    let allowed = reconcile::authorized(&client, &local, &latest)
        .await
        .unwrap();
    assert!(!allowed.contains(&Key::Property("RELATED".into())));
    assert!(
        transport.requests.lock().unwrap()[0]
            .url
            .ends_with("/entities/objects/private%2Ftarget")
    );
    let review = Review::new(local, latest, &allowed).unwrap();
    assert!(review.rows.is_empty() && review.discarded);
    let result = review.resolve(&BTreeMap::new()).unwrap();
    assert_eq!(result.inputs["RELATED"].text, "");
    assert!(result.model.process_context.is_none());
    assert!(matches!(
        result.original.unwrap().description,
        Presence::Missing
    ));
}

#[test]
fn workspace_reconciliation_requires_explicit_description_and_location_choices() {
    use openmis_ui::forms::reconcile_workspace::{WorkspaceDraft, WorkspaceReview};
    let record=dto::Entity::from_json(&serde_json::json!({"id":"project","kind":"projects","code":"PROJECT","revision":"old","description":"initial","properties":{},"placement":{"kind":"space","parent_id":"LAB"},"lifecycle":"active"}).to_string()).unwrap();
    let mut local = WorkspaceDraft::new(record.clone());
    local.description =
        openmis_contracts::values::Presence::Present(openmis_contracts::values::Nullable::Null);
    let mut latest = record;
    latest.revision.0 = "new".into();
    latest.description = openmis_contracts::values::Presence::Present(
        openmis_contracts::values::Nullable::Value("latest".into()),
    );
    let review = WorkspaceReview::new(local, latest, true).unwrap();
    assert!(review.resolve(&BTreeMap::new()).is_err());
    let resolved = review
        .resolve(&BTreeMap::from([(Key::Description, Choice::Local)]))
        .unwrap();
    let Intent::Update {
        revision, input, ..
    } = resolved.intent().unwrap()
    else {
        panic!("update required")
    };
    assert_eq!(revision, "new");
    assert!(input.placement.is_missing());
    assert!(matches!(
        input.description,
        openmis_contracts::values::Presence::Present(openmis_contracts::values::Nullable::Null)
    ));
}

#[test]
fn reconciliation_keeps_absence_null_and_empty_text_distinct() {
    use openmis_contracts::values::{Nullable, Presence};
    let model = FormModel::derive(
        &fixtures::native_type(vec![fixtures::assignment("NOTES", "1", false)]),
        &[fixtures::property("NOTES", "VARCHAR")],
        None,
    )
    .unwrap();
    for (stored, label) in [
        (None, "Absent"),
        (Some(Nullable::Null), "Unset"),
        (
            Some(Nullable::Value(dto::PropertyValue::Variant1(
                dto::ScalarValue::Text {
                    value: String::new(),
                },
            ))),
            "\"\" (empty text)",
        ),
    ] {
        let mut record = draft("observed", "7").original.unwrap();
        record.properties.0.clear();
        if let Some(value) = stored {
            record.properties.0.insert("NOTES".into(), value);
        }
        let latest = Draft::new(model.clone(), Some(record)).unwrap();
        let mut local = latest.clone();
        local.inputs.get_mut("NOTES").unwrap().mode = InputMode::Value;
        local.inputs.get_mut("NOTES").unwrap().text = "local".into();
        let review = Review::new(local, latest, &[Key::Property("NOTES".into())].into()).unwrap();
        assert_eq!(review.rows[0].latest, label);
        assert!(matches!(
            review
                .resolve(&BTreeMap::from([(
                    Key::Property("NOTES".into()),
                    Choice::Local
                )]))
                .unwrap()
                .intent(false)
                .unwrap(),
            Intent::Update {
                input: dto::UpdateEntityRequest {
                    properties: Presence::Present(_),
                    ..
                },
                ..
            }
        ));
    }
}
