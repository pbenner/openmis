//! Semantic constraints are tested after the shared structural boundary.
use openmis_domain::metadata::{bundle::*, semantic_validation::*};
use serde_json::{Value, json};

struct FixtureEnvironment {
    baseline: ModelBundle,
    dependencies: Vec<ModelBundle>,
}
impl BundleEnvironment for FixtureEnvironment {
    fn native_namespace(&self, namespace: &str) -> Option<String> {
        (namespace == "openbis").then(|| namespace.into())
    }
    fn supports_capability(&self, capability: &str) -> bool {
        [
            "openmis.model/base/1",
            "openmis.model/units-pint/1",
            "openmis.model/multiple-values/1",
            "openmis.model/json/1",
            "openmis.model/object-reference/1",
        ]
        .contains(&capability)
    }
    fn unit_capability(&self, syntax: &str) -> Option<&str> {
        (syntax == "pint").then_some("openmis.model/units-pint/1")
    }
    fn verifies_behavior(&self, _: &BehaviorReference) -> bool {
        false
    }
    fn verifies_inventory(&self, bundle: &ModelBundle) -> bool {
        let baseline = if bundle.package.id == self.baseline.package.id {
            Some(&self.baseline)
        } else {
            self.dependencies
                .iter()
                .find(|d| d.package.id == bundle.package.id)
        };
        baseline.is_some_and(|baseline| {
            bundle.inventory.source_counts == baseline.inventory.source_counts
                && bundle.inventory.source_files == baseline.inventory.source_files
                && bundle.inventory.mappings == baseline.inventory.mappings
        })
    }
    fn dependency(&self, dependency: &Dependency) -> Option<ResolvedDependency<'_>> {
        self.dependencies
            .iter()
            .find(|d| d.package.id == dependency.package_id)
            .map(|bundle| ResolvedDependency {
                bundle,
                digest: "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            })
    }
    fn native_reference(&self, _: DefinitionKind, _: &DefinitionRef) -> bool {
        false
    }
    fn supports_definition(&self, _: DefinitionKind, _: &Value) -> bool {
        true
    }
}
fn fixture() -> (Value, FixtureEnvironment) {
    let schema: Value = serde_json::from_str(include_str!(
        "../../specs/001-openmis-foundation/contracts/model-bundle.schema.json"
    ))
    .unwrap();
    let value = schema["examples"][0].clone();
    let baseline = openmis_server::model_bundle::parse(&value.to_string()).unwrap();
    (
        value,
        FixtureEnvironment {
            baseline,
            dependencies: vec![],
        },
    )
}
fn parsed(value: &Value) -> ModelBundle {
    openmis_contracts::decode("model-bundle.schema.json", &value.to_string()).unwrap();
    openmis_server::model_bundle::parse(&value.to_string()).unwrap()
}

#[test]
fn complete_example_is_semantically_valid_but_has_no_approval_state() {
    let (value, environment) = fixture();
    assert!(validate_bundle(&parsed(&value), &environment).is_ok());
}

#[test]
fn independent_declarative_provider_uses_the_same_domain_boundary() {
    let value: Value = serde_json::from_str(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    let bundle = parsed(&value);
    assert_eq!(
        bundle.inventory.method,
        InventoryMethod::IndependentDeclarativeSource
    );
    let environment = FixtureEnvironment {
        baseline: bundle.clone(),
        dependencies: vec![],
    };
    assert_eq!(validate_bundle(&bundle, &environment), Ok(()));
}

#[test]
fn source_omission_cannot_be_hidden_by_reducing_normalized_counts() {
    let (mut value, environment) = fixture();
    value["definitions"]["propertyAssignments"] = json!([]);
    value["inventory"]["normalizedCounts"]["propertyAssignments"] = json!(0);
    assert!(validate_bundle(&parsed(&value), &environment).is_err());
    value["definitions"]["propertyDefinitions"] = json!([]);
    value["inventory"]["normalizedCounts"]["propertyDefinitions"] = json!(0);
    value["inventory"]["sourceCounts"]["declaredPropertyAssignments"] = json!(0);
    value["inventory"]["mappings"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["sourceKind"] == "entity_type");
    value["definitions"]["entityTypes"][0]["ancestry"]["declaredAssignments"] = json!([]);
    value["definitions"]["entityTypes"][0]["ancestry"]["effectiveAssignments"] = json!([]);
    // Even an internally consistent rewrite must agree with independent source.
    assert_eq!(
        validate_bundle(&parsed(&value), &environment),
        Err(SemanticError::Inventory)
    );
}

#[test]
fn dangling_references_duplicate_codes_and_invented_namespaces_fail() {
    for (pointer, replacement) in [
        (
            "/definitions/propertyAssignments/0/property/code",
            json!("MISSING"),
        ),
        (
            "/definitions/entityTypes/0/ref/namespace",
            json!("local-shadow"),
        ),
        ("/inventory/normalizedCounts/entityTypes", json!(2)),
        (
            "/definitions/entityTypes/0/ancestry/effectiveAssignments",
            json!([]),
        ),
    ] {
        let (mut value, environment) = fixture();
        *value.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            validate_bundle(&parsed(&value), &environment).is_err(),
            "{pointer}"
        );
    }
    let (mut value, environment) = fixture();
    let duplicate = value["definitions"]["propertyDefinitions"][0].clone();
    value["definitions"]["propertyDefinitions"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    value["inventory"]["normalizedCounts"]["propertyDefinitions"] = json!(2);
    assert!(validate_bundle(&parsed(&value), &environment).is_err());
}

#[test]
fn cyclic_or_fabricated_ancestry_cannot_activate() {
    let (mut value, environment) = fixture();
    let own = value["definitions"]["entityTypes"][0]["ref"].clone();
    value["definitions"]["entityTypes"][0]["ancestry"]["declaredParents"] = json!([own]);
    assert!(validate_bundle(&parsed(&value), &environment).is_err());
}

#[test]
fn unknown_required_semantics_and_unresolved_dependencies_fail_closed() {
    let (mut value, environment) = fixture();
    value["requiredCapabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("unknown/behavior/1"));
    assert!(validate_bundle(&parsed(&value), &environment).is_err());
    let (mut value, environment) = fixture();
    value["dependencies"] = json!([{"packageId":"missing.provider","version":"1.0.0","generation":"v1","sourceCommit":"0000000000000000000000000000000000000000","bundleDigest":null}]);
    assert!(validate_bundle(&parsed(&value), &environment).is_err());
    let (mut value, _) = fixture();
    value["rawMetadata"] =
        json!([{"namespace":"local","key":"approval","value":true,"required":true,"source":null}]);
    assert!(openmis_server::model_bundle::parse(&value.to_string()).is_err());
}

#[test]
fn declared_overrides_and_inherited_values_are_checked_against_c3_sources() {
    let value: Value = serde_json::from_str(include_str!(
        "../../fixtures/metadata/inheritance.bundle.json"
    ))
    .unwrap();
    let environment = FixtureEnvironment {
        baseline: parsed(&value),
        dependencies: vec![],
    };
    assert_eq!(validate_bundle(&parsed(&value), &environment), Ok(()));
    let assignments = value["definitions"]["propertyAssignments"]
        .as_array()
        .unwrap();
    let inherited = assignments
        .iter()
        .position(|a| a["origin"] == "inherited")
        .unwrap();
    let overridden = assignments
        .iter()
        .position(|a| a["origin"] == "override")
        .unwrap();
    for (index, field, new) in [
        (inherited, "required", json!(true)),
        (inherited, "sourceAssignment", json!("absent")),
        (overridden, "overrides", json!(["absent"])),
    ] {
        let mut changed = value.clone();
        changed["definitions"]["propertyAssignments"][index][field] = new;
        assert!(
            validate_bundle(&parsed(&changed), &environment).is_err(),
            "{field}"
        );
    }
}

#[test]
fn dependency_graph_pins_exact_release_and_rejects_cycles_and_conflicts() {
    let (dependency, _) = fixture();
    let mut root = dependency.clone();
    root["package"]["id"] = json!("fixture.aggregate");
    root["dependencies"] = json!([{"packageId":dependency["package"]["id"],"version":"1.0.0","generation":"example","sourceCommit":dependency["provenance"]["sourceCommit"],"bundleDigest":null}]);
    let mut environment = FixtureEnvironment {
        baseline: parsed(&root),
        dependencies: vec![parsed(&dependency)],
    };
    assert_eq!(validate_bundle(&parsed(&root), &environment), Ok(()));
    let mut conflicting = dependency.clone();
    conflicting["definitions"]["propertyDefinitions"][0]["label"]["default"] =
        json!("Conflicting native property");
    environment.dependencies = vec![parsed(&conflicting)];
    assert_eq!(
        validate_bundle(&parsed(&root), &environment),
        Err(SemanticError::DuplicateIdentity)
    );
    environment.dependencies = vec![parsed(&dependency)];
    let mut changed = root.clone();
    changed["dependencies"][0]["version"] = json!("2.0.0");
    assert_eq!(
        validate_bundle(&parsed(&changed), &environment),
        Err(SemanticError::Dependency)
    );
    changed = root.clone();
    changed["dependencies"][0]["bundleDigest"] = json!({"algorithm":"sha256","value":"0000000000000000000000000000000000000000000000000000000000000000"});
    assert_eq!(
        validate_bundle(&parsed(&changed), &environment),
        Err(SemanticError::Dependency)
    );
    let mut cycle = dependency;
    cycle["dependencies"] = json!([{"packageId":"fixture.aggregate","version":"1.0.0","generation":"example","sourceCommit":root["provenance"]["sourceCommit"],"bundleDigest":null}]);
    environment.dependencies = vec![parsed(&cycle), parsed(&root)];
    assert_eq!(
        validate_bundle(&parsed(&root), &environment),
        Err(SemanticError::Dependency)
    );
}
