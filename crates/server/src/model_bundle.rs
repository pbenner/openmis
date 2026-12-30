//! Shared schema enforcement before pure domain bundle interpretation.
use openmis_domain::metadata::bundle::{BundleError, BundleSchemaValidator, ModelBundle};

struct ContractValidator;

impl BundleSchemaValidator for ContractValidator {
    fn validate(&self, document: &str) -> Result<(), BundleError> {
        openmis_contracts::decode("model-bundle.schema.json", document)
            .map(|_| ())
            .map_err(|_| BundleError::Contract)
    }
}

/// Parsing establishes structure only. It never grants source review, semantic
/// compatibility or permission to activate the returned definitions.
pub fn parse(document: &str) -> Result<ModelBundle, BundleError> {
    ModelBundle::parse(document, &ContractValidator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn example() -> Value {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../specs/001-openmis-foundation/contracts/model-bundle.schema.json"
        ))
        .unwrap();
        schema["examples"][0].clone()
    }

    #[test]
    fn parser_roundtrips_all_declarative_fields_without_granting_approval() {
        let value = example();
        let parsed = parse(&value.to_string()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), value);
    }

    #[test]
    fn parser_enforces_formats_nulls_unknown_fields_and_identity_constraints() {
        for (pointer, replacement) in [
            ("/provenance/preparedAt", json!("tomorrow")),
            ("/provenance/sourceCommit", json!("not-a-commit")),
            ("/provenance/catalogPath", json!("../outside")),
            ("/package/id", json!("")),
            ("/inventory/sourceCounts/objectDefinitions", json!(-1)),
        ] {
            let mut value = example();
            *value.pointer_mut(pointer).unwrap() = replacement;
            assert_eq!(
                parse(&value.to_string()).unwrap_err(),
                BundleError::Contract
            );
        }
        let mut value = example();
        value["approval"] = json!({"approved": true});
        assert!(parse(&value.to_string()).is_err());
        value.as_object_mut().unwrap().remove("approval");
        value["provenance"]
            .as_object_mut()
            .unwrap()
            .remove("sourceCommit");
        assert!(parse(&value.to_string()).is_err());
        let duplicate = example()
            .to_string()
            .replacen('{', "{\"format\":\"openmis.model/1\",", 1);
        assert!(parse(&duplicate).is_err());
    }
}
