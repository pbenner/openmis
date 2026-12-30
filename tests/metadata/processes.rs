//! Workflow structure and bindings reuse metadata; they never redefine it.
use openmis_contracts::Wire;
use openmis_domain::{
    catalog::{AuthorityPolicy, CatalogManifest, CatalogRelease, SuppliedArtifact},
    metadata::bundle::ModelBundle,
    process::{self, CatalogResolver, CatalogSelection, ProcessDraft, ProcessError},
};
use serde_json::json;

struct Catalog {
    release: CatalogRelease,
    bundle: ModelBundle,
}
impl CatalogResolver for Catalog {
    fn approved_release(&self, id: &str) -> Option<CatalogSelection<'_>> {
        (id == self.release.id()).then_some(CatalogSelection {
            release: &self.release,
            bundle: &self.bundle,
        })
    }
}
fn catalog() -> Catalog {
    let document = include_str!("../../fixtures/metadata/second-provider.bundle.json");
    let bundle: ModelBundle = openmis_server::model_bundle::parse(document).unwrap();
    let policies: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/metadata/review-policies.json")).unwrap();
    let value = &policies["providers"][1]["baseline"];
    let artifact = SuppliedArtifact {
        provider: "Quality".into(),
        package_id: bundle.package.id.0.clone(),
        generation: bundle.package.generation.clone(),
        version: bundle.package.version.clone(),
        source_repository: bundle.provenance.source_uri.clone(),
        source_revision: format!(
            "sha256:{}",
            value["source_archive_sha256"].as_str().unwrap()
        ),
        content_digest: value["bundle_sha256"].as_str().unwrap().into(),
        authority_ids: vec!["quality-maintainers".into()],
        bundle_path: "quality.json".into(),
    };
    let manifest = CatalogManifest {
        format: "openmis.catalog/1".into(),
        revision: "fixture-1".into(),
        fixture_only: true,
        authorities: vec![AuthorityPolicy {
            id: "quality-maintainers".into(),
            repository: artifact.source_repository.clone(),
            revision: "fixture-1".into(),
        }],
        releases: vec![artifact.clone()],
    };
    let release =
        CatalogRelease::supplied(&manifest, &artifact, &bundle, &artifact.content_digest).unwrap();
    Catalog { release, bundle }
}
fn draft(catalog: &Catalog) -> ProcessDraft {
    let document = json!({"name":"Specimen quality","purpose":"Review measured specimens","workspace":{"kind":"projects","id":"project-1"},"schema_release_ids":[catalog.release.id()],"proposal_ids":[],"steps":[
        {"id":"receive","title":"Receive specimen","instructions":"Record the measurement","responsible_roles":["technician"],"inputs":[],"outputs":[{"schema_release_id":catalog.release.id(),"kind":"objects","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]},
        {"id":"review","title":"Review results","instructions":"Review the recorded information","responsible_roles":["reviewer"],"inputs":[],"outputs":[],"required_properties":[],"depends_on":["receive"]}
    ]});
    openmis_contracts::dto::ProcessDraftRequest::from_json(&document.to_string()).unwrap();
    serde_json::from_value(document).unwrap()
}
#[test]
fn resolves_every_node_without_weakening_source_constraints() {
    let catalog = catalog();
    let draft = draft(&catalog);
    let original = serde_json::to_value(&catalog.bundle).unwrap();
    let model = process::compose(&draft, &catalog, true).unwrap();
    assert_eq!(model.nodes.len(), 2);
    let bindings = &model.nodes[0].bindings;
    assert_eq!(bindings.len(), 1);
    assert!(
        bindings[0]
            .properties
            .iter()
            .find(|p| p.definition.r#ref.code.0 == "QUALITY_SCORE")
            .unwrap()
            .required
    );
    assert!(
        !bindings[0]
            .properties
            .iter()
            .find(|p| p.definition.r#ref.code.0 == "QUALITY_STAGE")
            .unwrap()
            .required
    );
    assert!(model.nodes[1].bindings.is_empty());
    assert_eq!(model.catalog[0].id(), catalog.release.id());
    assert_eq!(serde_json::to_value(&catalog.bundle).unwrap(), original);
}
#[test]
fn process_can_require_an_existing_optional_property_but_cannot_invent_it() {
    let catalog = catalog();
    let mut draft = draft(&catalog);
    let binding = draft.steps[0].outputs[0].clone();
    draft.steps[0]
        .required_properties
        .push(process::PropertyRef {
            r#type: binding.clone(),
            property_code: "QUALITY_STAGE".into(),
        });
    assert!(
        process::compose(&draft, &catalog, true).unwrap().nodes[0].bindings[0]
            .properties
            .iter()
            .all(|p| p.required)
    );
    draft.steps[0].required_properties[0].property_code = "UNREVIEWED_NEW_FIELD".into();
    assert_eq!(
        process::compose(&draft, &catalog, true).err(),
        Some(ProcessError::MissingProperty)
    );
    // A property-only binding still resolves the entire source type and its rules.
    draft.steps[0].outputs.clear();
    draft.steps[0].required_properties[0].property_code = "QUALITY_STAGE".into();
    assert_eq!(
        process::compose(&draft, &catalog, true).unwrap().nodes[0].bindings[0]
            .properties
            .len(),
        2
    );
}
#[test]
fn rejects_cycles_dangling_edges_duplicate_ids_and_duplicate_bindings() {
    let catalog = catalog();
    let baseline = draft(&catalog);
    for case in 0..5 {
        let mut d = baseline.clone();
        match case {
            0 => d.steps[0].depends_on.push("review".into()),
            1 => d.steps[0].depends_on.push("missing".into()),
            2 => d.steps[1].id = "receive".into(),
            3 => d.steps[1].depends_on.push("receive".into()),
            _ => {
                let binding = d.steps[0].outputs[0].clone();
                d.steps[0].outputs.push(binding);
            }
        }
        assert!(process::compose(&d, &catalog, true).is_err(), "case {case}");
    }
}
#[test]
fn pending_proposals_are_draft_only_and_catalog_changes_never_rebind() {
    let catalog = catalog();
    let mut draft = draft(&catalog);
    draft.proposal_ids.push("proposal-1".into());
    assert!(process::compose(&draft, &catalog, false).is_ok());
    assert_eq!(
        process::compose(&draft, &catalog, true).err(),
        Some(ProcessError::PendingProposal)
    );
    draft.proposal_ids.clear();
    draft.schema_release_ids[0] = "schema:new-release".into();
    assert!(process::compose(&draft, &catalog, true).is_err());
}
#[test]
fn unknown_metadata_fields_and_ambiguous_names_never_become_configuration() {
    let mut catalog = catalog();
    let draft = draft(&catalog);
    let mut value = serde_json::to_value(&draft).unwrap();
    value["steps"][0]["property_definitions"] = json!([{"code":"NEW"}]);
    assert!(serde_json::from_value::<ProcessDraft>(value).is_err());
    let mut duplicate = catalog.bundle.definitions.entity_types[0].clone();
    duplicate.r#ref.namespace.0 = "other-provider".into();
    catalog.bundle.definitions.entity_types.push(duplicate);
    assert_eq!(
        process::compose(&draft, &catalog, true).err(),
        Some(ProcessError::AmbiguousDefinition)
    );
}
#[test]
fn graph_and_binding_work_is_bounded_and_input_order_does_not_impose_edges() {
    let catalog = catalog();
    let mut draft = draft(&catalog);
    draft.steps.reverse();
    assert!(process::compose(&draft, &catalog, true).is_ok());
    draft.steps[0].instructions = "x".repeat(65_537);
    assert_eq!(
        process::compose(&draft, &catalog, true).err(),
        Some(ProcessError::Budget)
    );
}
