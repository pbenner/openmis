#[path = "support/handover_fixture.rs"]
mod fixture;
#[path = "support/isolated.rs"]
mod isolated;
#[path = "support/process_fixture.rs"]
mod process_fixture;
use fixture::*;
use openmis_coordination::{
    handover::{Family, HandoverError, HandoverRequest, HandoverState},
    installation::{ActiveFamily, WriteMode},
};
use serde_json::json;
use sqlx::Connection;
use std::{collections::BTreeMap, fs};

#[tokio::test]
async fn physical_retirement_is_resumable_and_preserves_every_unsettled_participant() {
    let worker = process_fixture::StorageFixture::launch().await;
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let mut native = Databases::create().await;
    let versions: BTreeMap<_, _> = native
        .settings
        .iter()
        .map(|d| (d.database.clone(), "component-fixture"))
        .collect();
    sqlx::query("UPDATE openmis_control.installation SET id=$1,active_family='openbis',mode='read_only',epoch=0,release_manifest=$2 WHERE singleton").bind(&worker.installation).bind(json!({"release":"7.0.0","control_only_test":true,"database_versions":versions})).execute(&db.admin).await.unwrap();
    let (inventory, input) = native.configuration(&worker);
    let queue_path = worker.output.join("queue/commandQueue");
    let mut queue_pending = [-123_456_789i32, 12, 20]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect::<Vec<_>>();
    queue_pending.extend([0; 8]);
    fs::write(&queue_path, &queue_pending).unwrap();

    db.store
        .enroll_legacy_generation(&inventory, &input)
        .await
        .unwrap();
    let main = &native.settings[0];
    let mut old = connect(&role_url(&main.database_url, &native.old)).await;
    let gid = format!("{}_pending", native.old);
    sql(
        &mut old,
        format!("BEGIN; SELECT 1; PREPARE TRANSACTION '{gid}'"),
    )
    .await;
    let journal = worker.output.join("journal/pending");
    fs::write(&journal, b"unresolved fixture journal").unwrap();
    let mut messages = connect(&native.settings[1].database_url).await;
    sql(&mut messages,"INSERT INTO public.last_seen_messages(id,consumer_id,last_seen_message_id) VALUES(1,'handover-fixture-consumer',0)".into()).await;
    messages.close().await.unwrap();
    let handover = db
        .store
        .request_handover(HandoverRequest {
            target_family: Family::Openmis,
            expected_epoch: 1,
            compatibility_report_id: "component-assessment".into(),
        })
        .await
        .unwrap();
    let mut guard = db
        .store
        .handover_controller(&handover.id, handover.revision, inventory.clone())
        .await
        .unwrap();
    assert!(matches!(
        db.store
            .handover_controller(&handover.id, guard.record().revision, inventory.clone())
            .await,
        Err(HandoverError::Busy)
    ));
    let description = worker.engine(&["container", "inspect", &worker.id]);
    let description: serde_json::Value = serde_json::from_slice(&description.stdout).unwrap();
    let image = description[0]["Config"]["Image"].as_str().unwrap();
    let volume = format!("{}:/shared", worker.output.display());
    let rogue = worker.engine(&[
        "create",
        "--cgroups",
        "disabled",
        "--network",
        "none",
        "--volume",
        &volume,
        "--entrypoint",
        "/bin/true",
        image,
    ]);
    assert!(rogue.status.success());
    let rogue = String::from_utf8(rogue.stdout).unwrap().trim().to_owned();
    assert_eq!(guard.retire(&input).await, Err(HandoverError::Incomplete));
    assert!(
        guard
            .record()
            .verified_checks
            .get("retired_workers")
            .is_none()
    );
    assert!(sqlx::query("SELECT 1").execute(&mut old).await.is_ok());
    assert!(worker.engine(&["rm", &rogue]).status.success());
    assert_eq!(
        guard.verify_settled(&input).await,
        Err(HandoverError::Unsettled)
    );
    let blocked = guard.record().clone();
    assert_eq!(blocked.state, HandoverState::Blocked);
    for reason in [
        "prepared-transactions",
        "unknown-mutators",
        "message-consumers",
        "journal:journal",
        "queue:queue",
    ] {
        assert!(
            blocked.blocking_reasons.iter().any(|r| r.contains(reason)),
            "missing blocker {reason}: {:?}",
            blocked.blocking_reasons
        );
    }
    assert_eq!(db.store.installation().await.unwrap().unwrap().epoch, 1);
    assert!(sqlx::query("SELECT 1").execute(&mut old).await.is_err());
    let fresh = role_url(&main.database_url, &native.old)
        .parse::<sqlx::postgres::PgConnectOptions>()
        .unwrap();
    assert!(sqlx::PgConnection::connect_with(&fresh).await.is_err());
    assert!(!worker.engine(&["start", &worker.id]).status.success());
    assert_eq!(
        fs::read(worker.output.join("held-file")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(&journal).unwrap(), b"unresolved fixture journal");
    assert_eq!(fs::read(&queue_path).unwrap(), queue_pending);
    guard.release().await.unwrap();
    let mut admin = connect(&main.database_url).await;
    let remains: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_prepared_xacts WHERE gid=$1)")
            .bind(&gid)
            .fetch_one(&mut admin)
            .await
            .unwrap();
    assert!(remains);
    // Resolve only the test's known, read-only prepared transaction and its own
    // synthetic pending work; product handover never discards unresolved work.
    sql(&mut admin, format!("ROLLBACK PREPARED '{gid}'")).await;
    sql(
        &mut admin,
        format!("ALTER ROLE {} NOLOGIN", native.outsider),
    )
    .await;
    admin.close().await.unwrap();
    fs::remove_file(journal).unwrap();
    let mut consumed = queue_pending;
    consumed[4..8].copy_from_slice(&20i32.to_be_bytes());
    fs::write(&queue_path, consumed).unwrap();

    let mut messages = connect(&native.settings[1].database_url).await;
    sql(&mut messages,"UPDATE public.last_seen_messages SET last_seen_message_id=(SELECT max(id) FROM public.messages) WHERE consumer_id='handover-fixture-consumer'".into()).await;
    messages.close().await.unwrap();
    let reversal = db
        .store
        .request_handover(HandoverRequest {
            target_family: Family::Openbis,
            expected_epoch: 1,
            compatibility_report_id: "component-reversal".into(),
        })
        .await
        .unwrap();
    let superseded = db.store.handover(&handover.id).await.unwrap().unwrap();
    assert_eq!(
        superseded.superseded_by.as_deref(),
        Some(reversal.id.as_str())
    );
    assert!(reversal.verified_checks.get("database_fences").is_none());
    assert!(reversal.verified_checks.get("settled").is_none());
    assert_eq!(db.store.installation().await.unwrap().unwrap().epoch, 1);
    let handover = reversal;
    let mut resumed = db
        .store
        .handover_controller(&handover.id, handover.revision, inventory.clone())
        .await
        .unwrap();
    resumed.verify_settled(&input).await.unwrap();
    assert_eq!(resumed.record().state, HandoverState::LegacyVerifying);
    let (mut profile, observed) = native.component_profile().await;
    let acceptance = std::mem::take(&mut profile.acceptance);
    assert_eq!(
        resumed
            .activate(&input, &profile, &observed)
            .await
            .unwrap_err(),
        HandoverError::Incomplete
    );
    let failed = db.store.handover(&handover.id).await.unwrap().unwrap();
    assert_eq!(failed.state, HandoverState::Blocked);
    assert_eq!(
        db.store.installation().await.unwrap().unwrap().mode,
        WriteMode::Blocked
    );
    profile.acceptance = acceptance;
    activate_cli(
        &db, &worker, &failed, &inventory, &input, &profile, &observed,
    )
    .await;
    let completed = db.store.handover(&handover.id).await.unwrap().unwrap();
    assert_eq!(completed.state, HandoverState::LegacyActive);
    assert_eq!(completed.new_epoch, Some(2));
    assert_eq!(
        completed.verified_checks["assessment"]["qualification_scope"],
        serde_json::to_value(profile.qualification_scope).unwrap()
    );
    assert_eq!(
        completed.verified_checks["assessment"]["certified_capabilities"],
        serde_json::to_value(&profile.certified_capabilities).unwrap()
    );
    let installation = db.store.installation().await.unwrap().unwrap();
    assert_eq!(installation.active_family, ActiveFamily::Openbis);
    assert!(!installation.admission_open);
    let revision: i64 =
        sqlx::query_scalar("SELECT revision FROM openmis_control.derived_search_generation")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(revision, 1);
    assert!(
        db.store
            .abort_handover(&handover.id, completed.revision, "too late")
            .await
            .is_err()
    );
    for (epoch, target) in [(2, Family::Openmis), (3, Family::Openbis)] {
        let next =
            process_fixture::StorageFixture::launch_generation(Some(&worker.installation), epoch)
                .await;
        native.next_generation(epoch).await;
        let (inventory, input) = native.configuration(&next);
        sqlx::query("UPDATE openmis_control.derived_search_generation SET rebuilt_epoch=$1")
            .bind(epoch)
            .execute(&db.admin)
            .await
            .unwrap();
        let h = db
            .store
            .request_handover(HandoverRequest {
                target_family: target,
                expected_epoch: epoch,
                compatibility_report_id: format!("component-return-{epoch}"),
            })
            .await
            .unwrap();
        let guard = db
            .store
            .handover_controller(&h.id, h.revision, inventory)
            .await
            .unwrap();
        let h = guard.activate(&input, &profile, &observed).await.unwrap();
        assert_eq!(h.new_epoch, Some(epoch + 1));
        assert_eq!(
            h.state,
            if target == Family::Openmis {
                HandoverState::OpenmisActive
            } else {
                HandoverState::LegacyActive
            }
        );
        let search: (i64, Option<i64>) = sqlx::query_as(
            "SELECT revision,rebuilt_epoch FROM openmis_control.derived_search_generation",
        )
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert_eq!(search, (epoch, None));
        assert!(!next.engine(&["start", &next.id]).status.success());
        assert_eq!(
            fs::read(next.output.join("held-file")).unwrap(),
            b"original"
        );
    }
    assert!(!native.recovery.is_empty());
    db.admin.close().await;
    db.store.close().await;
}
