//! Full pinned-source graph test with controlled target/dependency ports.
//! This proves reconciliation and semantic graph checks, not native activation.
use openmis_compatibility::openbis_7_0::bam_behaviors::{
    DATE_RANGE_CAPABILITY, DATE_RANGE_NAME, DATE_RANGE_SHA256,
};
use openmis_domain::metadata::{bundle::*, semantic_validation::*};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::PathBuf};

fn input(name: &str) -> String {
    let path =
        PathBuf::from(std::env::var_os(name).expect("Explicit full BAM source evidence required"));
    assert!(path.is_absolute());
    fs::read_to_string(path).unwrap()
}
struct SourceFixture {
    inventory: Value,
    resolve_institutional: bool,
}
impl BundleEnvironment for SourceFixture {
    fn native_namespace(&self, namespace: &str) -> Option<String> {
        (namespace == "openbis").then(|| namespace.into())
    }
    fn supports_capability(&self, capability: &str) -> bool {
        [
            "openmis.model/base/1",
            "openmis.model/units-pint/1",
            "openmis.model/object-reference/1",
            DATE_RANGE_CAPABILITY,
        ]
        .contains(&capability)
    }
    fn unit_capability(&self, syntax: &str) -> Option<&str> {
        (syntax == "pint").then_some("openmis.model/units-pint/1")
    }
    fn verifies_behavior(&self, behavior: &BehaviorReference) -> bool {
        behavior.r#ref.code.0 == DATE_RANGE_NAME
            && behavior.source_reference == DATE_RANGE_NAME
            && behavior.kind == BehaviorReferenceKind::EntityValidation
            && behavior.required_capability.0 == DATE_RANGE_CAPABILITY
            && matches!(&behavior.source_code_digest,Nullable::Value(d) if d.value==DATE_RANGE_SHA256)
    }
    fn verifies_inventory(&self, bundle: &ModelBundle) -> bool {
        if serde_json::to_value(&bundle.inventory.source_counts).unwrap()
            != self.inventory["counts"]
            || serde_json::to_value(&bundle.inventory.source_files).unwrap()
                != self.inventory["source_files"]
        {
            return false;
        }
        let mut expected = BTreeSet::new();
        for definition in self.inventory["definitions"].as_array().unwrap() {
            let vocabulary = definition["kind"] == "vocabulary";
            let location = &definition["source"];
            let identity = |source: &Value, kind: &str| {
                (
                    source["path"].as_str().unwrap().to_owned(),
                    source["symbol"].as_str().unwrap().to_owned(),
                    kind.to_owned(),
                )
            };
            expected.insert(identity(
                location,
                if vocabulary {
                    "vocabulary"
                } else {
                    "entity_type"
                },
            ));
            if definition["fields"]["validation_script"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
            {
                expected.insert(identity(location, "behavior_reference"));
            }
            for member in definition["members"].as_array().unwrap() {
                expected.insert(identity(
                    &member["source"],
                    if vocabulary {
                        "vocabulary_term"
                    } else {
                        "property_assignment"
                    },
                ));
            }
        }
        let actual = bundle
            .inventory
            .mappings
            .iter()
            .map(|m| {
                (
                    m.source.path.0.clone(),
                    m.source.symbol.clone(),
                    serde_json::to_value(&m.source_kind)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
            })
            .collect();
        expected == actual
    }
    fn dependency(&self, _: &Dependency) -> Option<ResolvedDependency<'_>> {
        None
    }
    fn native_reference(&self, kind: DefinitionKind, reference: &DefinitionRef) -> bool {
        self.resolve_institutional
            && kind == DefinitionKind::Vocabulary
            && reference.namespace.0 == "openbis"
            && [
                "BAM_FLOOR",
                "BAM_HOUSE",
                "BAM_LOCATION",
                "BAM_LOCATION_COMPLETE",
                "BAM_OE",
                "BAM_ROOM",
                "PERSON_STATUS",
            ]
            .contains(&reference.code.0.as_str())
    }
    // Controlled semantic-graph target only, never advertised as a native profile.
    fn supports_definition(&self, _: DefinitionKind, _: &Value) -> bool {
        true
    }
}

#[test]
fn full_source_accounting_and_ancestry_preserve_external_dependency_requirements() {
    let bundle =
        openmis_server::model_bundle::parse(&input("OPENMIS_BAM_PREPARED_BUNDLE")).unwrap();
    assert_eq!(bundle.package.version, "0.20.0");
    use openmis_compatibility::openbis_7_0::model_projection::{SourceSemantics, project};
    let projection = project(&bundle, SourceSemantics::BamV0).unwrap();
    assert_eq!(projection.len(), 247 + 1447 + 4526 + 185 + 5590 + 1);
    let mut invalid = bundle.clone();
    invalid
        .definitions
        .entity_types
        .iter_mut()
        .find(|t| matches!(&t.validation_behavior, Nullable::Value(_)))
        .unwrap()
        .r#ref
        .kind = EntityTypeRefKind::Object;
    assert!(project(&invalid, SourceSemantics::BamV0).is_err());
    let mut invalid = bundle.clone();
    invalid
        .definitions
        .property_definitions
        .iter_mut()
        .find(|p| p.r#ref.code.0 == "START_DATE")
        .unwrap()
        .data_type = PropertyDefinitionDataType::VARCHAR;
    assert!(project(&invalid, SourceSemantics::BamV0).is_err());
    assert!(
        projection
            .iter()
            .filter(|d| d.key.kind == openmis_domain::metadata::preview::DefinitionKind::Assignment)
            .all(|d| d.native["show_raw_value"] == true)
    );
    assert!(
        matches!(&bundle.provenance.source_commit,Nullable::Value(c) if c.0=="97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14")
    );
    let mut fixture = SourceFixture {
        inventory: serde_json::from_str(&input("OPENMIS_BAM_SOURCE_INVENTORY")).unwrap(),
        resolve_institutional: false,
    };
    assert_eq!(
        validate_bundle(&bundle, &fixture),
        Err(SemanticError::MissingReference)
    );
    fixture.resolve_institutional = true;
    assert_eq!(validate_bundle(&bundle, &fixture), Ok(()));
}
