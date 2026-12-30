//! Synthetic dataset variant of the independent provider fixture.
pub fn document() -> String {
    use serde_json::{Value, json};
    let mut document: Value = serde_json::from_str(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap();
    document["package"]["id"] = json!("org.openmis.fixtures.dataset-quality");
    document["inventory"]["sourceCounts"]["objectDefinitions"] = json!(0);
    document["inventory"]["sourceCounts"]["datasetDefinitions"] = json!(1);
    let entity = &mut document["definitions"]["entityTypes"][0];
    entity["ref"]["kind"] = json!("dataset");
    entity["generatedCode"] = Value::Null;
    entity["datasetPresentation"] = json!({"mainFilePattern":null,"mainFilePath":null});
    for assignment in document["definitions"]["propertyAssignments"]
        .as_array_mut()
        .unwrap()
    {
        assignment["ownerType"]["kind"] = json!("dataset");
        assignment["declaredIn"]["kind"] = json!("dataset");
    }
    document.to_string()
}
