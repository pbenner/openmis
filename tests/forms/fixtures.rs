use openmis_contracts::{Wire, dto};
use serde_json::{Value, json};

pub fn property(code: &str, datatype: &str) -> dto::PropertyDefinition {
    dto::PropertyDefinition::from_json(&json!({"code":code,"datatype":datatype,"label":format!("Label {code}"),"description":"Native field help","unit":null,"vocabulary_code":null,"reference_type_code":null,"multivalued":false,"native_metadata":"{\"internal\":false}"}).to_string()).unwrap()
}
pub fn assignment(code: &str, ordinal: &str, required: bool) -> Value {
    json!({"property_code":code,"required":required,"multivalued":false,"label":format!("Assigned {code}"),"description":"Assignment help","section":"Measurement","ordinal":ordinal,"editable":true,"visible":true,"native_metadata":"{\"internal\":false,\"behavior\":null}"})
}
pub fn native_type(assignments: Vec<Value>) -> dto::EntityType {
    dto::EntityType::from_json(&json!({"kind":"objects","code":"QUALITY_SPECIMEN","revision":"type:1","label":"Quality specimen","description":"Specimen metadata","ancestry":[],"assignments":assignments,"required_behaviors":[],"native_metadata":"{\"internal\":false,\"object_options\":{\"auto_generated_code\":false}}"}).to_string()).unwrap()
}
pub fn quality() -> (dto::EntityType, Vec<dto::PropertyDefinition>) {
    let mut stage = property("QUALITY_STAGE", "CONTROLLEDVOCABULARY");
    stage.vocabulary_code = openmis_contracts::values::Presence::Present(
        openmis_contracts::values::Nullable::Value("QUALITY_STAGES".into()),
    );
    (
        native_type(vec![
            assignment("QUALITY_STAGE", "10", false),
            assignment("QUALITY_SCORE", "2", true),
        ]),
        vec![stage, property("QUALITY_SCORE", "INTEGER")],
    )
}
pub fn release() -> dto::SchemaCatalogRelease {
    let bundle: Value = serde_json::from_str(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    dto::SchemaCatalogRelease::from_json(&json!({"entry":{"id":"quality-release","provider":"Independent fixture","package_id":bundle["package"]["id"],"generation":bundle["package"]["generation"],"version":bundle["package"]["version"],"source_repository":bundle["provenance"]["sourceUri"],"source_revision":"fixture-source","content_digest":"a".repeat(64),"authority_ids":["quality-maintainers"],"approval_basis":"upstream_release","availability":"active","required_capabilities":bundle["requiredCapabilities"],"proposal_id":null},"bundle":bundle}).to_string()).unwrap()
}
pub fn process() -> (dto::ProcessDefinition, dto::ProcessSubmissionContext) {
    let binding = json!({"schema_release_id":"quality-release","kind":"objects","type_code":"QUALITY_SPECIMEN"});
    let process=dto::ProcessDefinition::from_json(&json!({"id":"workflow","revision":"published:1","name":"Measurement","purpose":"Measure received specimens","workspace":{"kind":"spaces","id":"LAB"},"schema_release_ids":["quality-release"],"proposal_ids":[],"steps":[{"id":"measure","title":"Measure","instructions":"Record the score and stage","responsible_roles":["Researcher"],"inputs":[],"outputs":[binding.clone()],"required_properties":[{"type":binding.clone(),"property_code":"QUALITY_STAGE"}],"depends_on":[]}],"state":"published","published_revision":"published:1","author_id":"steward","updated_at":"2026-12-29T00:00:00Z"}).to_string()).unwrap();
    let context=dto::ProcessSubmissionContext::from_json(&json!({"process_id":"workflow","process_revision":"published:1","node_id":"measure","binding_role":"output","binding":binding}).to_string()).unwrap();
    (process, context)
}
