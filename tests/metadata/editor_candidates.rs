//! UI-to-contract-to-domain checks. Inventory trust is an explicit controlled
//! test port; passing these checks does not grant source or native approval.
use openmis_contracts::{Wire, bundle as b};
use openmis_domain::metadata::{bundle as d, semantic_validation::*};
use openmis_ui::proposals::{self, PropertyInput};
use serde_json::Value;

struct ControlledEnvironment {
    inventory: d::Inventory,
    trust_inventory: bool,
}
impl BundleEnvironment for ControlledEnvironment {
    fn native_namespace(&self, namespace: &str) -> Option<String> {
        (namespace == "openbis").then(|| namespace.into())
    }
    fn supports_capability(&self, capability: &str) -> bool {
        [
            "openmis.model/base/1",
            "openmis.model/units-pint/1",
            "openmis.model/json/1",
            "openmis.model/object-reference/1",
            openmis_compatibility::openbis_7_0::bam_behaviors::DATE_RANGE_CAPABILITY,
        ]
        .contains(&capability)
    }
    fn unit_capability(&self, syntax: &str) -> Option<&str> {
        (syntax == "pint").then_some("openmis.model/units-pint/1")
    }
    fn verifies_behavior(&self, behavior: &d::BehaviorReference) -> bool {
        use openmis_compatibility::openbis_7_0::bam_behaviors::*;
        behavior.r#ref.code.0 == DATE_RANGE_NAME
            && behavior.required_capability.0 == DATE_RANGE_CAPABILITY
            && matches!(&behavior.source_code_digest,d::Nullable::Value(digest) if digest.value==DATE_RANGE_SHA256)
    }
    fn verifies_inventory(&self, bundle: &d::ModelBundle) -> bool {
        self.trust_inventory && bundle.inventory == self.inventory
    }
    fn dependency(&self, _: &d::Dependency) -> Option<ResolvedDependency<'_>> {
        None
    }
    fn native_reference(&self, kind: DefinitionKind, r: &d::DefinitionRef) -> bool {
        kind == DefinitionKind::Vocabulary
            && r.namespace.0 == "openbis"
            && [
                "BAM_FLOOR",
                "BAM_HOUSE",
                "BAM_LOCATION",
                "BAM_LOCATION_COMPLETE",
                "BAM_OE",
                "BAM_ROOM",
                "PERSON_STATUS",
            ]
            .contains(&r.code.0.as_str())
    }
    fn supports_definition(&self, _: DefinitionKind, _: &Value) -> bool {
        true
    }
}
fn validate(bundle: &b::ModelBundle) {
    let document = bundle.to_json().unwrap();
    let candidate = openmis_server::model_bundle::parse(&document).unwrap();
    let mut environment = ControlledEnvironment {
        inventory: candidate.inventory.clone(),
        trust_inventory: true,
    };
    assert_eq!(validate_bundle(&candidate, &environment), Ok(()));
    environment.trust_inventory = false;
    assert_eq!(
        validate_bundle(&candidate, &environment),
        Err(SemanticError::Inventory)
    );
}
fn extend(bundle: &mut b::ModelBundle, owner: b::EntityTypeRef) {
    let vocabulary = b::DefinitionRef {
        namespace: owner.namespace.clone(),
        code: b::Code("PROPOSED_STAGES".into()),
    };
    proposals::add_vocabulary(
        bundle,
        vocabulary.clone(),
        "New stages".into(),
        "vocabulary-1",
    )
    .unwrap();
    proposals::add_term(
        bundle,
        &vocabulary,
        "PREPARED".into(),
        "Prepared".into(),
        "term-1",
    )
    .unwrap();
    let target = b::EntityTypeRef {
        namespace: owner.namespace.clone(),
        kind: b::EntityTypeRefKind::Object,
        code: b::Code("PROPOSED_OBJECT".into()),
    };
    proposals::add_type(bundle, target.clone(), "Extended object".into(), "type-1").unwrap();
    for (code, datatype, vocab, target) in [
        (
            "PROPOSED_NOTE",
            b::PropertyDefinitionDataType::VARCHAR,
            None,
            None,
        ),
        (
            "PROPOSED_STAGE",
            b::PropertyDefinitionDataType::CONTROLLEDVOCABULARY,
            Some(vocabulary),
            None,
        ),
        (
            "PROPOSED_RELATION",
            b::PropertyDefinitionDataType::OBJECT,
            None,
            Some(target),
        ),
        (
            "PROPOSED_JSON",
            b::PropertyDefinitionDataType::JSON,
            None,
            None,
        ),
    ] {
        proposals::add_property(
            bundle,
            &owner,
            PropertyInput {
                code: code.into(),
                label: code.into(),
                description: String::new(),
                data_type: datatype,
                vocabulary: vocab,
                reference_target: target,
                required: false,
            },
            &code.replace('_', "-"),
        )
        .unwrap();
    }
    let i = bundle
        .definitions
        .property_assignments
        .iter()
        .position(|a| a.property.code.0 == "PROPOSED_NOTE" && a.owner_type == owner)
        .unwrap();
    proposals::set_required(bundle, i, true).unwrap();
    validate(bundle);
}
#[test]
fn structured_candidate_edits_cross_strict_wire_and_semantic_boundaries() {
    let mut bundle = b::ModelBundle::from_json(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    let owner = bundle.definitions.entity_types[0].r#ref.clone();
    extend(&mut bundle, owner);
}
#[test]
#[ignore = "Requires explicitly located pinned full BAM artifact"]
fn full_bam_extensions_preserve_c3_expansions() {
    let path = std::path::PathBuf::from(
        std::env::var_os("OPENMIS_BAM_PREPARED_BUNDLE").expect("pinned BAM artifact"),
    );
    assert!(path.is_absolute());
    let mut bundle = b::ModelBundle::from_json(&std::fs::read_to_string(path).unwrap()).unwrap();
    let owner = bundle
        .definitions
        .entity_types
        .iter()
        .max_by_key(|t| {
            bundle
                .definitions
                .entity_types
                .iter()
                .filter(|other| other.ancestry.linearization.contains(&t.r#ref))
                .count()
        })
        .unwrap()
        .r#ref
        .clone();
    assert!(
        bundle
            .definitions
            .entity_types
            .iter()
            .any(|t| t.ancestry.linearization.contains(&owner))
    );
    extend(&mut bundle, owner);
}

#[test]
fn edited_inventory_cannot_be_promoted_through_the_supplied_catalog_constructor() {
    use openmis_domain::catalog::*;
    let mut bundle = openmis_server::model_bundle::parse(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    let artifact = SuppliedArtifact {
        provider: "controlled-fixture".into(),
        package_id: bundle.package.id.0.clone(),
        generation: bundle.package.generation.clone(),
        version: bundle.package.version.clone(),
        source_repository: bundle.provenance.source_uri.clone(),
        source_revision: match &bundle.provenance.source_archive_digest {
            d::Nullable::Value(d) => format!("sha256:{}", d.value),
            _ => unreachable!(),
        },
        content_digest: "a".repeat(64),
        authority_ids: vec!["fixture-source".into()],
        bundle_path: "quality.json".into(),
    };
    let manifest = CatalogManifest {
        format: "openmis.catalog/1".into(),
        revision: "fixture-policy".into(),
        fixture_only: true,
        authorities: vec![AuthorityPolicy {
            id: "fixture-source".into(),
            repository: artifact.source_repository.clone(),
            revision: "policy:1".into(),
        }],
        releases: vec![artifact.clone()],
    };
    assert!(
        CatalogRelease::supplied(&manifest, &artifact, &bundle, &artifact.content_digest).is_ok()
    );
    bundle.inventory.method = d::InventoryMethod::ProposedDeclarativeSource;
    assert_eq!(
        CatalogRelease::supplied(&manifest, &artifact, &bundle, &artifact.content_digest),
        Err(CatalogError::Authority)
    );
}
