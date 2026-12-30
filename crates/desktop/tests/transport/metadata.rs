use super::{Server, Store, capabilities};
use openmis_contracts::{Wire, dto};
use openmis_desktop::{
    Error,
    credentials::{CredentialKey, SecretStore},
    transport::NativeClient,
};
use openmis_ui::artifacts::MetadataSource;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[tokio::test]
async fn metadata_export_requires_an_approved_destination_and_exact_selected_content() {
    let bundle = dto::ModelBundle::from_json(include_str!(
        "../../../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap()
    .to_json()
    .unwrap();
    let expected = bundle.clone();
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            let mut value: Value = serde_json::from_str(&capabilities("1")).unwrap();
            value["operations"] = json!(["export_model_bundle"]);
            return (200, vec![], value.to_string());
        }
        assert!(request.starts_with("GET /api/v1/models/model/bundle "));
        assert!(request.contains("authorization: Bearer metadata-session-token"));
        (200, vec![], bundle.clone())
    }));
    let store = Store::default();
    store
        .write(
            &CredentialKey::new("instance", &server.profile()).unwrap(),
            "metadata-session-token",
        )
        .unwrap();
    let client = NativeClient::new(server.profile(), "instance", store).unwrap();
    client
        .request(server.request("GET", "capabilities", None))
        .await
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let source = MetadataSource::ActivatedModel {
        model_id: "model".into(),
    };
    let sha = format!("{:x}", Sha256::digest(expected.as_bytes()));
    assert!(
        client
            .export_metadata("unapproved".into(), source.clone(), sha.clone())
            .await
            .is_err()
    );
    let path = root.path().join("review ü.json");
    let approved = client.approve_destination(path.clone()).await.unwrap();
    client
        .export_metadata(approved.handle, source.clone(), sha.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    assert!(client.approve_destination(path.clone()).await.is_err());
    let stale_path = root.path().join("stale.json");
    let stale = client
        .approve_destination(stale_path.clone())
        .await
        .unwrap();
    assert!(matches!(
        client
            .export_metadata(stale.handle, source.clone(), "0".repeat(64))
            .await,
        Err(Error::InvalidResponse)
    ));
    assert!(!stale_path.exists());
    let cancelled_path = root.path().join("cancelled.json");
    let cancelled = client
        .approve_destination(cancelled_path.clone())
        .await
        .unwrap();
    client.cancel_local_work();
    assert!(
        client
            .export_metadata(cancelled.handle, source, sha)
            .await
            .is_err()
    );
    assert!(!cancelled_path.exists());
}
