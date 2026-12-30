use openmis_contracts::{Wire, bundle as b, values::Nullable};
use openmis_ui::proposals::{self, PropertyInput};

fn bundle() -> b::ModelBundle {
    b::ModelBundle::from_json(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap()
}
#[test]
fn extensions_preserve_source_and_reconcile_descendant_assignments() {
    let mut candidate = bundle();
    let baseline = candidate.clone();
    let parent = candidate.definitions.entity_types[0].r#ref.clone();
    let mut child = candidate.definitions.entity_types[0].clone();
    child.r#ref.code.0 = "CHILD".into();
    child.ancestry.declared_parents = vec![parent.clone()];
    child.ancestry.linearization = vec![parent.clone()];
    child.ancestry.declared_assignments.clear();
    child.ancestry.effective_assignments.clear();
    candidate.definitions.entity_types.push(child);
    proposals::add_property(
        &mut candidate,
        &parent,
        PropertyInput {
            code: "EXTRA_NOTE".into(),
            label: "Extra note".into(),
            description: "Context".into(),
            data_type: b::PropertyDefinitionDataType::VARCHAR,
            vocabulary: None,
            reference_target: None,
            required: true,
        },
        "test-addition-1",
    )
    .unwrap();
    assert_eq!(candidate.provenance, baseline.provenance);
    assert_eq!(
        candidate.definitions.property_definitions[..2],
        baseline.definitions.property_definitions
    );
    assert_eq!(
        candidate.definitions.property_assignments[..2],
        baseline.definitions.property_assignments
    );
    assert_eq!(
        candidate.inventory.method,
        b::InventoryMethod::ProposedDeclarativeSource
    );
    let added = &candidate.definitions.property_assignments[2..];
    assert_eq!(added.len(), 2);
    assert!(added.iter().all(|a| a.required));
    assert_eq!(
        added[1].source_assignment,
        Nullable::Value(added[0].id.clone())
    );
    assert!(
        candidate
            .inventory
            .mappings
            .last()
            .unwrap()
            .normalized_pointers
            .contains(&"/definitions/propertyAssignments/3".into())
    );
    let before = candidate.clone();
    let input = PropertyInput {
        code: "EXTRA_NOTE".into(),
        label: "Duplicate".into(),
        description: String::new(),
        data_type: b::PropertyDefinitionDataType::VARCHAR,
        vocabulary: None,
        reference_target: None,
        required: false,
    };
    assert!(proposals::add_property(&mut candidate, &parent, input, "test-addition-2").is_err());
    assert_eq!(candidate, before);
    b::ModelBundle::from_json(&candidate.to_json().unwrap()).unwrap();
}

#[test]
fn proposal_history_and_evidence_links_preserve_opaque_identifiers_and_reject_credentials() {
    use openmis_ui::state::Route;
    assert_eq!(
        Route::parse(&proposals::link("proposal/ü", Some("audit:+/7"))),
        Route::SchemaProposal {
            id: "proposal/ü".into(),
            revision: Some("audit:+/7".into())
        }
    );
    for invalid in [
        "/schema-proposals/a/b",
        "/schema-proposals/%00",
        "/schema-proposals/a/revisions/%00",
        "/schema-proposals/a/revisions/b/c",
    ] {
        assert_eq!(Route::parse(invalid), Route::NotFound);
    }
    assert_eq!(
        proposals::evidence_uris(
            "https://example.invalid/review/1\nhttps://example.invalid/review/1"
        )
        .unwrap()
        .len(),
        1
    );
    for invalid in [
        "javascript:alert(1)",
        "https://name:secret@example.invalid/review",
        "",
        "http://example.invalid/review",
    ] {
        assert!(proposals::evidence_uris(invalid).is_err());
    }
}

#[tokio::test]
async fn proposal_transport_budgets_are_scoped_and_operation_reads_follow_negotiated_capabilities()
{
    use super::*;
    use openmis_ui::transport::ResponseBudget;
    use serde_json::json;
    let caps=json!({"api_version":"1","server_version":"fixture","installation_id":"fixture","active_family":"openmis","write_mode":"enabled","epoch":"1","entity_kinds":[],"property_kinds":[],"operations":["get_schema_proposal"],"compatibility_profiles":[],"features":[],"search_index_state":"unavailable","model_revision":"1","max_page_size":200,"transfer_chunk_bytes":8388608}).to_string();
    let page = r#"{"items":[],"page":{"has_more":false,"next_cursor":null}}"#;
    let oversized = format!(
        "{}{page}",
        " ".repeat(ResponseBudget::Ordinary.max_bytes() + 1)
    );
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized.clone(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: caps,
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized.clone(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized.clone(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized.clone(),
            },
            HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: oversized,
            },
        ])),
    });
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    assert_eq!(
        client.list_operations(None).await.unwrap_err().code(),
        "response_too_large"
    );
    client.get_capabilities().await.unwrap();
    client.list_operations(None).await.unwrap();
    client
        .list_schema_proposals(Some("opaque/+ ü"))
        .await
        .unwrap();
    assert_eq!(
        client.list_schema_catalog(None).await.unwrap_err().code(),
        "response_too_large"
    );
    client.forget_session();
    assert_eq!(
        client.list_operations(None).await.unwrap_err().code(),
        "response_too_large"
    );
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(
        requests[2].response_budget,
        ResponseBudget::ProposalOperation
    );
    assert_eq!(requests[3].response_budget, ResponseBudget::SchemaProposal);
    assert!(
        requests[3]
            .url
            .contains("limit=1&cursor=opaque%2F%2B+%C3%BC")
    );
    assert_eq!(
        ResponseBudget::SchemaReviewPackage.max_bytes(),
        192 * 1024 * 1024
    );
}
