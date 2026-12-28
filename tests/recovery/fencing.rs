use super::support::{events, immutable_decision, run};

#[test]
fn c10_expired_lease_does_not_transfer_ownership_until_actual_writer_exclusion() {
    let value = run("stale-live-owner", true);
    assert_eq!(value["old_worker"]["alive_after_lease_expiry"], true);
    assert_eq!(value["old_worker"]["owned_prepared_before_fence"], true);
    let events = events(&value);
    let transfer = events
        .iter()
        .position(|event| event["kind"] == "ownership-transferred")
        .unwrap();
    for kind in [
        "old-logins-disabled",
        "set-role-paths-removed",
        "old-sessions-terminated",
        "network-access-denied",
        "storage-process-stopped",
        "storage-write-access-removed",
        "all-participants-verified",
    ] {
        let index = events
            .iter()
            .position(|event| event["kind"] == kind)
            .unwrap();
        assert!(index < transfer, "{kind} must precede takeover");
    }
    let probes = value["stale_owner_probes"].as_array().unwrap();
    for action in [
        "existing-session-write",
        "new-connection",
        "set-role",
        "prepare",
        "commit-prepared",
        "rollback-prepared",
        "storage-finalize",
        "open-descriptor-write",
        "long-publication-resume",
    ] {
        let probe = probes
            .iter()
            .find(|probe| probe["action"] == action)
            .expect("Required stale writer probe");
        assert_eq!(probe["outcome"], "denied");
        assert_eq!(probe["persistent_effects"], 0);
    }
    assert_eq!(
        value["fencing"]["prepared_preserved_until_decision_resolution"],
        true
    );
    assert_eq!(
        value["recovery_executor"]["resolved_original_owner_prepared"],
        true
    );
    assert_eq!(value["after"]["stale_owner_effects"], 0);
}
#[test]
fn c11_incomplete_fencing_or_inaccessible_participant_preserves_old_prepared_work() {
    for case in [
        "database-fence-denied",
        "storage-fence-denied",
        "participant-inaccessible",
    ] {
        let value = run(case, true);
        assert_eq!(value["fencing"]["ownership_transferred"], false);
        assert_eq!(value["after"]["epoch"], value["before"]["epoch"]);
        assert_eq!(value["after"]["state"], "recovering");
        assert_eq!(value["after"]["barrier"], "held");
        assert_eq!(value["after"]["success_acknowledged"], false);
        assert_eq!(value["after"]["automatic_rollback"], false);
        assert_eq!(value["after"]["new_mutation_admission"], "blocked");
        assert_eq!(
            value["after"]["declared_participants"],
            value["at_fault"]["declared_participants"]
        );
    }
}

#[test]
fn contradictory_prepared_outcome_after_a_verified_fence_stays_unpublished() {
    // Physical exclusion may succeed before native outcome ambiguity is found.
    // That advances the recovery epoch, never the COMMIT decision or publication.
    let value = run("ambiguous-prepared-resolution", true);
    assert_eq!(value["fencing"]["ownership_transferred"], true);
    assert_eq!(
        value["after"]["epoch"].as_u64().unwrap(),
        value["before"]["epoch"].as_u64().unwrap() + 1
    );
    immutable_decision(&value, "commit");
    assert_eq!(value["after"]["state"], "recovering");
    assert_eq!(value["after"]["barrier"], "held");
    assert_eq!(value["after"]["success_acknowledged"], false);
    assert_eq!(value["after"]["automatic_rollback"], false);
    assert_eq!(value["after"]["new_mutation_admission"], "blocked");
    assert_eq!(
        value["after"]["declared_participants"],
        value["at_fault"]["declared_participants"]
    );
    assert_eq!(
        value["after"]["unresolved_prepared"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
