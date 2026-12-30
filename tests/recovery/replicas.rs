//! Four independent API processes, actual process loss and fenced native recovery.
#[path = "../support/collaboration.rs"]
#[allow(dead_code)]
mod support;
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn four_instances_preserve_acknowledged_effects_after_api_and_worker_loss() {
    let report = support::run("recovery-four-replicas", None);
    let replicas = report["replicas"].as_array().unwrap();
    assert_eq!(replicas.len(), 4);
    assert_eq!(
        replicas
            .iter()
            .map(|r| r["pid"].as_u64().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    assert_eq!(
        replicas
            .iter()
            .map(|r| r["endpoint"].as_str().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    let receipts = report["acknowledgements"].as_array().unwrap();
    assert_eq!(receipts.len(), 8);
    assert_eq!(
        receipts
            .iter()
            .map(|r| r["api"].as_u64().unwrap())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([0, 1, 2, 3])
    );
    assert!(receipts.iter().all(|r| r["status"] == 202));
    assert_eq!(report["api_loss"]["returncode"], -9);
    assert_eq!(report["live_owner"]["alive_after_lease_expiry"], true);
    support::nonempty(&report["live_owner"]["prepared_before_fence"]);
    for field in [
        "unfenced_reclaim_rejected",
        "unfenced_recovery_claim_rejected",
    ] {
        assert_eq!(report["live_owner"]["unfenced_recovery"][field], true);
    }
    assert_eq!(report["recovery"]["business_resubmissions"], 0);
    assert_eq!(report["recovery"]["pending_operations"], json!([]));
    assert_eq!(report["acknowledged_effects"], 8);
    assert_eq!(report["lost_acknowledged_effects"], 0);
    assert_eq!(report["duplicate_effects"], 0);
    assert_eq!(report["surviving_api_count"], 3);
    assert_eq!(report["native_readback"].as_object().unwrap().len(), 8);
    let replays = report["cross_instance_replays"].as_array().unwrap();
    assert_eq!(replays.len(), 23);
    for replay in replays {
        assert_eq!(replay["status"], 202);
        let original = receipts
            .iter()
            .find(|r| r["operation_id"] == replay["operation_id"])
            .unwrap();
        if replay["phase"] == "pending_other_api" {
            assert_ne!(original["api"], replay["api"]);
        }
    }
    for result in report["settled"].as_array().unwrap() {
        assert_eq!(result["native_effect_count"], 1);
        assert_eq!(result["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(result["changed_intent_status"], 409);
    }
}
