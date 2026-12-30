use super::*;

#[tokio::test]
async fn cross_storage_copy_retains_a_source_participant_through_commit_abort_and_recovery() {
    for outcome in [Outcome::Commit, Outcome::Abort] {
        let db = isolated::create().await;
        let source_settings = settings(&db.installation);
        let mut target_settings = settings(&db.installation);
        target_settings.resource = "storage-destination".into();
        fs::create_dir(source_settings.committed_root.join("source")).unwrap();
        fs::write(
            source_settings.committed_root.join("source/file"),
            b"original bytes",
        )
        .unwrap();
        fs::create_dir(target_settings.committed_root.join("destination")).unwrap();
        let source = StorageParticipant::open(db.store.clone(), source_settings.clone(), None)
            .await
            .unwrap();
        let destination = StorageParticipant::open(
            db.store.clone(),
            target_settings.clone(),
            Some(Arc::new(InterruptOnce {
                point: StoragePoint::AfterImagePublished,
                hit: AtomicBool::new(false),
            })),
        )
        .await
        .unwrap();
        let source_tree = source.inspect_tree("source", 64, 65536).await.unwrap();
        let target_tree = destination
            .inspect_tree("destination", 64, 65536)
            .await
            .unwrap();
        let bytes = destination
            .stage_copy_from(
                &source,
                "source/file",
                &source_tree.entries()["source/file"],
            )
            .await
            .unwrap();
        let admissions = vec![
            source
                .admission_ordered(vec![source_tree], vec![])
                .await
                .unwrap(),
            destination
                .admission_ordered(
                    vec![target_tree],
                    vec![StorageChange::Put {
                        path: "destination/copy".into(),
                        expected: None,
                        content: bytes,
                    }],
                )
                .await
                .unwrap(),
        ];
        let op = db
            .store
            .admit_operation(
                request(),
                1,
                OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 4096,
                    max_targets: 64,
                },
                || async {
                    Ok(AdmissionEvidence {
                        participants: admissions,
                        allocated_ids: vec![],
                        targets: vec!["source".into(), "destination".into()],
                    })
                },
            )
            .await
            .unwrap()
            .operation
            .id;
        let tickets = db.store.participants(&op, 1).await.unwrap();
        assert_eq!(tickets.len(), 2);
        let destination_ticket = tickets
            .iter()
            .find(|t| t.resource() == target_settings.resource)
            .unwrap();
        assert!(matches!(
            source.admitted_projection(destination_ticket).await,
            Err(StorageError::IntegrityIncident)
        ));
        let target_projection = destination
            .admitted_projection(destination_ticket)
            .await
            .unwrap();
        assert_eq!(target_projection.objects.len(), 2);
        for ticket in &tickets {
            let driver = if ticket.resource() == source_settings.resource {
                &source
            } else {
                &destination
            };
            driver.prepare(ticket).await.unwrap();
        }
        assert!(
            !target_settings
                .committed_root
                .join("destination/copy")
                .exists()
        );
        let permit = db
            .store
            .record_decision(&op, 1, decision(outcome))
            .await
            .unwrap();
        for ticket in &tickets {
            let driver = if ticket.resource() == source_settings.resource {
                &source
            } else {
                &destination
            };
            let resolved = driver.resolve(&permit, ticket).await;
            if outcome == Outcome::Commit && ticket.resource() == target_settings.resource {
                assert_eq!(resolved, Err(StorageError::Interrupted));
                let restarted =
                    StorageParticipant::open(db.store.clone(), target_settings.clone(), None)
                        .await
                        .unwrap();
                restarted.resolve(&permit, ticket).await.unwrap();
            } else {
                resolved.unwrap();
            }
        }
        if outcome == Outcome::Commit {
            for (path, expected) in &target_projection.objects {
                assert_eq!(
                    destination.inspect_object(path).await.unwrap().as_ref(),
                    Some(expected)
                );
            }
        }
        assert_eq!(
            fs::read(source_settings.committed_root.join("source/file")).unwrap(),
            b"original bytes"
        );
        if outcome == Outcome::Commit {
            assert_eq!(
                fs::read(target_settings.committed_root.join("destination/copy")).unwrap(),
                b"original bytes"
            );
        } else {
            assert!(
                !target_settings
                    .committed_root
                    .join("destination/copy")
                    .exists()
            );
        }
        db.admin.close().await;
        db.store.close().await;
    }
}

#[tokio::test]
async fn cross_storage_staging_and_read_only_admission_reject_changed_source_versions() {
    let db = isolated::create().await;
    let a = settings(&db.installation);
    let mut b = settings(&db.installation);
    b.resource = "storage-destination".into();
    fs::create_dir(a.committed_root.join("source")).unwrap();
    fs::write(a.committed_root.join("source/file"), b"old").unwrap();
    let source = StorageParticipant::open(db.store.clone(), a.clone(), None)
        .await
        .unwrap();
    let destination = StorageParticipant::open(db.store.clone(), b, None)
        .await
        .unwrap();
    let observed = source.inspect_tree("source", 64, 65536).await.unwrap();
    fs::write(a.committed_root.join("source/file"), b"changed").unwrap();
    assert!(matches!(
        destination
            .stage_copy_from(&source, "source/file", &observed.entries()["source/file"])
            .await,
        Err(StorageError::Conflict)
    ));
    assert!(matches!(
        source.admission_ordered(vec![observed], vec![]).await,
        Err(StorageError::Conflict)
    ));
    assert!(matches!(
        source.admission_ordered(vec![], vec![]).await,
        Err(StorageError::Invalid)
    ));
    db.admin.close().await;
    db.store.close().await;
}
