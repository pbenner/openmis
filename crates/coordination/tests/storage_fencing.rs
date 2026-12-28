//! Real local runtime test, with a descendant holding a writable file descriptor.
#[path = "support/process_fixture.rs"]
mod process_fixture;
use openmis_coordination::fencing::{FenceError, retire_container};
use process_fixture::StorageFixture;
use std::{fs, time::Duration};
#[tokio::test]
async fn retirement_closes_descendant_descriptors_and_prevents_restart() {
    let fixture = StorageFixture::launch().await;
    let id = fixture.id.clone();
    let output = &fixture.output;
    let installation = &fixture.installation;
    let mut wrong = fixture.settings();
    wrong.epoch = 2;
    assert_eq!(
        retire_container(wrong).await.unwrap_err(),
        FenceError::WrongIdentity
    );
    assert!(
        fixture
            .engine(&["container", "exists", &id])
            .status
            .success()
    );
    let retired = retire_container(fixture.settings()).await.unwrap();
    assert_eq!(retired.container_id(), id);
    fs::write(
        output.join("release"),
        b"resume long write through held descriptor",
    )
    .unwrap();
    assert!(!fixture.engine(&["start", &id]).status.success());
    assert!(
        !fixture
            .engine(&[
                "exec",
                "--user",
                "65534:65534",
                &id,
                "/fencing-probe",
                "/storage"
            ])
            .status
            .success()
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(fs::read(output.join("held-file")).unwrap(), b"original");
    fs::write(output.join("verified.json"),serde_json::to_vec_pretty(&serde_json::json!({"retired_container":id,"installation":installation,"epoch":1,"descriptor_contents":"original","restart_denied":true,"old_execution_denied":true})).unwrap()).unwrap();
}
