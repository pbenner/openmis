//! Transaction-level adapter checks in a disposable copy of the native schema.
//! This deliberately does not qualify source approval, publication, or handover.
#[path = "native_writes/support.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    model_inspection::{inspect_in, revision_in},
    model_mutations::ModelWriter,
    mutations::MutationError,
};
use openmis_domain::metadata::preview::*;
use serde_json::{Value, json};
use support::*;

#[tokio::test]
async fn native_transactions_match_observed_defaults_and_preserve_rollback_and_recheck_rules() {
    let f = fixture().await;
    let writer = ModelWriter::new(f.access.clone(), BUDGET).unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    let original = revision_in(&mut tx, BUDGET).await.unwrap();
    let sequence: Value = sqlx::query_scalar(
        "SELECT jsonb_build_array(last_value,is_called) FROM sample_type_id_seq",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    // The writer accepts only a consistent, bounded adapter projection, even
    // when an internal caller constructs TargetDefinition directly.
    for (kind, field, value) in [
        (DefinitionKind::Property, "data_type", json!("VARCHAR")),
        (DefinitionKind::Property, "label", json!("x".repeat(129))),
        (DefinitionKind::Assignment, "required", json!(false)),
    ] {
        let mut malformed = f.targets.clone();
        malformed
            .iter_mut()
            .find(|d| d.key.kind == kind && d.key.code.ends_with("Z_SCORE"))
            .unwrap()
            .native[field] = value;
        assert_eq!(
            writer
                .validate_in(&mut tx, &f.actor, &original, malformed, vec![])
                .await
                .err(),
            Some(MutationError::Invalid)
        );
    }
    assert_eq!(
        writer
            .validate_in(&mut tx, &f.observer, &original, f.targets.clone(), vec![])
            .await
            .err(),
        Some(MutationError::Forbidden)
    );
    assert_eq!(
        writer
            .validate_in(
                &mut tx,
                &f.actor,
                "native-model:stale",
                f.targets.clone(),
                vec![]
            )
            .await
            .err(),
        Some(MutationError::Precondition)
    );
    let mut plan = writer
        .validate_in(&mut tx, &f.actor, &original, f.targets.clone(), vec![])
        .await
        .unwrap();
    assert_eq!(plan.allocated_ids().len(), 14);
    assert!(!plan.assessment().no_op());
    assert_eq!(revision_in(&mut tx, BUDGET).await.unwrap(), original);
    assert_eq!(
        sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_array(last_value,is_called) FROM sample_type_id_seq"
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap(),
        sequence
    );
    let mut competing = f.pool.begin().await.unwrap();
    assert_eq!(
        writer
            .validate_in(
                &mut competing,
                &f.actor,
                &original,
                f.targets.clone(),
                vec![]
            )
            .await
            .err(),
        Some(MutationError::Busy)
    );
    competing.rollback().await.unwrap();
    plan.apply_in(&mut tx, "Synthetic transaction rollback test")
        .await
        .unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let created = snapshot(&mut tx, &f.prefix).await;
    compare_defaults(&created, &f.oracle);
    assert_eq!(
        created["controlled_vocabularies"][0]["source_uri"],
        format!("urn:openmis:fixture:{}", f.prefix)
    );
    assert!(plan.native_revision().is_some());
    tx.rollback().await.unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    assert_eq!(revision_in(&mut tx, BUDGET).await.unwrap(), original);
    assert_ne!(
        sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_array(last_value,is_called) FROM sample_type_id_seq"
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap(),
        sequence
    );
    assert_eq!(
        plan.apply_in(&mut tx, "Reusing another transaction is forbidden")
            .await
            .err(),
        Some(MutationError::Changed)
    );
    sqlx::query("SAVEPOINT before_validation")
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut invalidated = writer
        .validate_in(&mut tx, &f.actor, &original, f.targets.clone(), vec![])
        .await
        .unwrap();
    sqlx::query("ROLLBACK TO SAVEPOINT before_validation")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        invalidated
            .apply_in(&mut tx, "Savepoint rollback releases validation locks")
            .await
            .err(),
        Some(MutationError::Changed)
    );
    tx.rollback().await.unwrap();

    let mut tx = f.pool.begin().await.unwrap();
    let mut plan = writer
        .validate_in(&mut tx, &f.actor, &original, f.targets.clone(), vec![])
        .await
        .unwrap();
    plan.apply_in(&mut tx, "Synthetic committed metadata")
        .await
        .unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let committed = plan.native_revision().unwrap().to_string();
    tx.commit().await.unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    assert_eq!(revision_in(&mut tx, BUDGET).await.unwrap(), committed);
    let before = snapshot(&mut tx, &f.prefix).await;
    let managed: Vec<_> = f.targets.iter().map(|d| d.key.clone()).collect();
    let mut noop = writer
        .validate_in(
            &mut tx,
            &f.actor,
            &committed,
            f.targets.clone(),
            managed.clone(),
        )
        .await
        .unwrap();
    assert!(noop.assessment().no_op());
    assert!(noop.allocated_ids().is_empty());
    noop.apply_in(&mut tx, "Idempotent source reapplication")
        .await
        .unwrap();
    noop.recheck_in(&mut tx, &f.access).await.unwrap();
    assert_eq!(noop.native_revision(), Some(committed.as_str()));
    assert_eq!(snapshot(&mut tx, &f.prefix).await, before);
    tx.commit().await.unwrap();

    // Rejected demotion and uniqueness edits leave the native fingerprint intact.
    let mut invalid = f.targets.clone();
    invalid
        .iter_mut()
        .find(|d| d.key.kind == DefinitionKind::Term && d.native["official"] == true)
        .unwrap()
        .native["official"] = json!(false);
    let mut tx = f.pool.begin().await.unwrap();
    assert_eq!(
        writer
            .validate_in(&mut tx, &f.actor, &committed, invalid, managed.clone())
            .await
            .err(),
        Some(MutationError::Unsupported)
    );
    let mut invalid = f.targets.clone();
    invalid
        .iter_mut()
        .find(|d| d.key.kind == DefinitionKind::Assignment && d.native["unique"] == true)
        .unwrap()
        .native["unique"] = json!(false);
    assert_eq!(
        writer
            .validate_in(&mut tx, &f.actor, &committed, invalid, managed.clone())
            .await
            .err(),
        Some(MutationError::Unsupported)
    );
    assert_eq!(revision_in(&mut tx, BUDGET).await.unwrap(), committed);
    tx.rollback().await.unwrap();

    let mut updated = f.targets.clone();
    for d in &mut updated {
        match d.key.kind {
            DefinitionKind::Property => {
                d.native["label"] = json!("Updated label");
                d.native["description"] = json!("Updated description");
                if d.key.code.ends_with("Z_SCORE") {
                    d.native["data_type"] = json!("VARCHAR");
                    d.constraints.datatype = Some("VARCHAR".into());
                }
            }
            DefinitionKind::Assignment => {
                if d.key.code.ends_with("Z_SCORE") {
                    d.constraints.datatype = Some("VARCHAR".into());
                }
            }
            DefinitionKind::Vocabulary => {
                d.native["url_template"] = json!("urn:openmis:fixture:updated")
            }
            DefinitionKind::Term => {
                d.native["label"] = json!("Updated term");
                d.native["official"] = json!(true);
            }
            _ => {}
        }
    }
    let mut tx = f.pool.begin().await.unwrap();
    let mut plan = writer
        .validate_in(
            &mut tx,
            &f.actor,
            &committed,
            updated.clone(),
            managed.clone(),
        )
        .await
        .unwrap();
    assert!(plan.allocated_ids().is_empty());
    plan.apply_in(&mut tx, "Unused datatype, label and vocabulary changes")
        .await
        .unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let after = snapshot(&mut tx, &f.prefix).await;
    for table in [
        "sample_types",
        "experiment_types",
        "data_set_types",
        "sample_type_property_types",
        "experiment_type_property_types",
        "data_set_type_property_types",
    ] {
        assert_eq!(
            before[table], after[table],
            "Derived constraint changes must preserve {table}"
        );
    }
    for (a, b) in before["property_types"]
        .iter()
        .zip(&after["property_types"])
    {
        assert_eq!(a["meta_data"], b["meta_data"]);
        assert_ne!(a["registration_timestamp"], b["registration_timestamp"]);
        assert_eq!(a["pers_id_registerer"], b["pers_id_registerer"]);
    }
    for (a, b) in before["controlled_vocabulary_terms"]
        .iter()
        .zip(&after["controlled_vocabulary_terms"])
    {
        assert_ne!(a["registration_timestamp"], b["registration_timestamp"]);
        assert_eq!(b["is_official"], true);
    }
    assert_ne!(
        before["controlled_vocabularies"][0]["modification_timestamp"],
        after["controlled_vocabularies"][0]["modification_timestamp"]
    );
    assert_eq!(
        after["controlled_vocabularies"][0]["source_uri"],
        "urn:openmis:fixture:updated"
    );
    let revised = plan.native_revision().unwrap().to_string();
    tx.commit().await.unwrap();

    let mut tx = f.pool.begin().await.unwrap();
    for d in &mut updated {
        if d.key.kind == DefinitionKind::Assignment {
            d.native["ordinal"] = json!(if d.key.code.ends_with("Z_SCORE") {
                3
            } else {
                4
            });
            d.native["required"] = json!(false);
            d.constraints.required = false;
            d.native["visible_in_edit"] = json!(true);
            d.native["show_raw_value"] = json!(true);
        }
    }
    let mut plan = writer
        .validate_in(
            &mut tx,
            &f.actor,
            &revised,
            updated.clone(),
            managed.clone(),
        )
        .await
        .unwrap();
    plan.apply_in(&mut tx, "Assignment set update")
        .await
        .unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let assigned = snapshot(&mut tx, &f.prefix).await;
    for table in ["sample_types", "experiment_types", "data_set_types"] {
        assert_eq!(after[table], assigned[table]);
    }
    for table in [
        "sample_type_property_types",
        "experiment_type_property_types",
        "data_set_type_property_types",
    ] {
        for i in 0..2 {
            assert_ne!(
                after[table][i]["registration_timestamp"],
                assigned[table][i]["registration_timestamp"]
            );
            for field in [
                "ordinal",
                "is_mandatory",
                "is_unique",
                "is_shown_edit",
                "show_raw_value",
            ] {
                assert_eq!(
                    assigned[table][i][field],
                    f.oracle["assignments_and_terms_updated"][table][i][field]
                );
            }
        }
    }
    // Permission and fingerprint are checked again even inside an otherwise
    // valid transaction, immediately before a coordinator could prepare it.
    sqlx::query("SAVEPOINT before_revoke")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee=$1")
        .bind(f.actor.parse::<i64>().unwrap())
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        plan.recheck_in(&mut tx, &f.access).await.err(),
        Some(MutationError::Forbidden)
    );
    sqlx::query("ROLLBACK TO SAVEPOINT before_revoke")
        .execute(&mut *tx)
        .await
        .unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    sqlx::query(
        "UPDATE sample_types SET description=description||' altered' WHERE starts_with(code,$1)",
    )
    .bind(&f.prefix)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        plan.recheck_in(&mut tx, &f.access).await.err(),
        Some(MutationError::Changed)
    );
    tx.rollback().await.unwrap();

    // Conservative removal requires native references to be absent in the
    // locked snapshot; remove assignments, then their definitions, then types.
    let mut tx = f.pool.begin().await.unwrap();
    let mut remaining = f.targets.clone();
    for kinds in [
        vec![DefinitionKind::Assignment],
        vec![DefinitionKind::Property, DefinitionKind::Term],
        vec![
            DefinitionKind::Object,
            DefinitionKind::Collection,
            DefinitionKind::Dataset,
            DefinitionKind::Vocabulary,
        ],
    ] {
        let scope = remaining.iter().map(|d| d.key.clone()).collect::<Vec<_>>();
        remaining.retain(|d| !kinds.contains(&d.key.kind));
        // Keep already updated surviving definitions exact during removals.
        let state = inspect_in(
            &mut tx,
            &[],
            &remaining.iter().map(|d| d.key.clone()).collect::<Vec<_>>(),
            BUDGET,
        )
        .await
        .unwrap();
        remaining = state
            .observations
            .into_iter()
            .map(|o| o.current.unwrap())
            .collect();
        let revision = revision_in(&mut tx, BUDGET).await.unwrap();
        let mut plan = writer
            .validate_in(&mut tx, &f.actor, &revision, remaining.clone(), scope)
            .await
            .unwrap();
        plan.apply_in(&mut tx, "Synthetic metadata cleanup")
            .await
            .unwrap();
        plan.recheck_in(&mut tx, &f.access).await.unwrap();
    }
    assert_eq!(revision_in(&mut tx, BUDGET).await.unwrap(), original);
    let events:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(e) FROM events e WHERE starts_with(identifiers,$1) ORDER BY entity_type,identifiers").bind(&f.prefix).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(events.len(), 3);
    for event in events {
        assert_eq!(event["event_type"], "DELETION");
        assert_eq!(event["reason"], "Synthetic metadata cleanup");
        assert_eq!(event["pers_id_registerer"], f.actor.parse::<i64>().unwrap());
        assert_eq!(event["identifiers"], event["description"]);
        assert!(event["content"].is_null());
        assert!(
            f.oracle["definitions_deleted"]["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["entity_type"] == event["entity_type"])
        );
    }
    tx.commit().await.unwrap();
    f.pool.close().await;
}
