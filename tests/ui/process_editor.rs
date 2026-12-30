use super::*;
use openmis_contracts::values::Nullable;
use openmis_ui::processes::{self, Metadata};
use serde_json::{Value, json};

#[test]
fn pins_and_source_requirements_survive_workflow_edits_without_implied_upgrades() {
    let release = Arc::new(super::catalog_tests::release());
    let mut metadata = Metadata::default();
    metadata.can_pin(&release).unwrap();
    metadata.insert(release.clone()).unwrap();
    let mut draft = processes::empty();
    draft.schema_release_ids.push(release.entry.id.clone());
    let choice = metadata
        .choices(&draft.schema_release_ids, "quality_specimen")
        .pop()
        .unwrap();
    let rows = metadata.properties(&choice.binding).unwrap();
    assert!(
        rows.iter()
            .any(|r| r.reference.property_code == "QUALITY_SCORE" && r.source_required)
    );
    assert!(
        rows.iter()
            .any(|r| r.reference.property_code == "QUALITY_STAGE" && !r.source_required)
    );
    let mut first = processes::node("prepare".into());
    first.outputs.push(choice.binding.clone());
    let mut second = processes::node("review".into());
    second.depends_on.push(first.id.clone());
    draft.steps = vec![first, second];
    assert!(!processes::can_depend(&draft.steps, "prepare", "review"));
    assert!(processes::can_depend(&draft.steps, "review", "prepare"));
    assert!(processes::pinned_in_use(&draft, &release.entry.id.0));
    let mut upgrade = (*release).clone();
    upgrade.entry.id.0 = "new-release".into();
    upgrade.entry.version = "2.0.0".into();
    assert!(metadata.can_pin(&upgrade).is_err());
    assert_eq!(
        metadata
            .get(&release.entry.id.0)
            .unwrap()
            .release
            .entry
            .version,
        "1.0.0"
    );
    processes::remove_node(&mut draft, "prepare");
    assert!(draft.steps[0].depends_on.is_empty());
    assert!(!processes::pinned_in_use(&draft, &release.entry.id.0));
    assert_eq!(
        draft.schema_release_ids,
        std::slice::from_ref(&release.entry.id)
    );
    metadata.remove(&release.entry.id.0);
    metadata.can_pin(&upgrade).unwrap();
}

#[test]
fn ambiguous_definitions_cannot_be_chosen_and_incomplete_assignments_are_explicit() {
    let release = super::catalog_tests::release();
    let ids = vec![release.entry.id.clone()];
    let mut duplicate = release.clone();
    let mut t = duplicate.bundle.0.definitions.entity_types[0].clone();
    t.r#ref.namespace.0 = "different".into();
    duplicate.bundle.0.definitions.entity_types.push(t);
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(duplicate)).unwrap();
    assert!(metadata.choices(&ids, "").is_empty());
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(release.clone())).unwrap();
    let mut activated = release.clone();
    activated.entry.availability = dto::SchemaCatalogEntryAvailability::Active;
    metadata.insert(Arc::new(activated)).unwrap();
    assert_eq!(
        metadata.get(&ids[0].0).unwrap().release.entry.availability,
        dto::SchemaCatalogEntryAvailability::Active
    );
    let selected = metadata.choices(&ids, "").remove(0).binding;
    let mut changed = release.clone();
    changed.bundle.0.definitions.property_assignments.pop();
    assert!(
        metadata.insert(Arc::new(changed.clone())).is_err(),
        "same immutable identity cannot change"
    );
    let mut incomplete = Metadata::default();
    incomplete.insert(Arc::new(changed)).unwrap();
    assert!(incomplete.properties(&selected).is_err());
    let mut blocked = release;
    blocked.entry.availability = dto::SchemaCatalogEntryAvailability::Withdrawn;
    assert!(Metadata::default().can_pin(&blocked).is_err());
}

#[test]
fn publication_uses_only_the_saved_draft_and_explicit_revision_routes() {
    let record = dto::ProcessDefinition {
        name: "Workflow".into(),
        purpose: "Purpose".into(),
        workspace: dto::EntityRef {
            kind: dto::EntityKind::Spaces,
            id: dto::Id("LAB".into()),
        },
        schema_release_ids: vec![dto::Id("release".into())],
        proposal_ids: vec![],
        steps: vec![processes::node("review".into())],
        id: dto::Id("id/ü".into()),
        revision: dto::Revision("rev/2".into()),
        state: dto::ProcessDefinitionState::Draft,
        published_revision: Nullable::Value("rev/1".into()),
        author_id: dto::Id("actor".into()),
        updated_at: dto::Timestamp("2026-12-29T10:00:00Z".into()),
    };
    let mut draft = processes::draft(&record);
    assert!(processes::publication_ready(Some(&record), &draft));
    draft.purpose = "Edited".into();
    assert!(!processes::publication_ready(Some(&record), &draft));
    let mut pending = record.clone();
    pending.proposal_ids.push(dto::Id("proposal".into()));
    assert!(!processes::publication_ready(
        Some(&pending),
        &processes::draft(&pending)
    ));
    assert_eq!(
        Route::parse(&processes::link(&record.id.0, Some(&record.revision.0))),
        Route::Process {
            id: record.id.0,
            revision: Some(record.revision.0)
        }
    );
    assert_eq!(
        Route::parse("/processes//processes/nested"),
        Route::NotFound
    );
}

#[tokio::test]
async fn process_transport_preserves_exact_draft_idempotency_and_publication_revision() {
    let operation=json!({"id":"operation","revision":"1","operation_id":"update_process","state":"queued","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":true}).to_string();
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from(
            (0..3)
                .map(|_| HttpResponse {
                    status: 202,
                    headers: BTreeMap::new(),
                    body: operation.clone(),
                })
                .collect::<Vec<_>>(),
        )),
    });
    let client = Client::new(endpoint("/other/api/v1/"), fixture.clone());
    let mut draft = processes::empty();
    draft.name = "Workflow".into();
    draft.workspace.id.0 = "LAB".into();
    draft.schema_release_ids = vec![dto::Id("release".into())];
    draft.steps = vec![processes::node("node".into())];
    client
        .update_process("id/ü", "stable-process-key", "rev/2", &draft)
        .await
        .unwrap();
    client
        .update_process("id/ü", "stable-process-key", "rev/2", &draft)
        .await
        .unwrap();
    client
        .publish_process("id/ü", "stable-publish-key", "rev/2")
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].headers, requests[1].headers);
    assert_eq!(requests[0].body, requests[1].body);
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].headers["if-match"], "\"rev/2\"");
    assert_eq!(
        serde_json::from_str::<Value>(requests[2].body.as_ref().unwrap()).unwrap(),
        json!({"expected_draft_revision":"rev/2"})
    );
    assert!(requests[2].url.ends_with("processes/id%2F%C3%BC/publish"));
}
