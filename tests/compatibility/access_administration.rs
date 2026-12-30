//! T127: native access mutations, effective permissions and attributed history.
#[path = "../support/automation.rs"]
mod support;

#[test]
fn identities_groups_memberships_and_grants_roundtrip_with_native_history() {
    let r = support::run("access-native-roundtrip");
    let operations = r["operations"].as_object().unwrap();
    for name in [
        "list_identities",
        "create_identity",
        "get_identity",
        "update_identity",
        "delete_identity",
        "list_groups",
        "create_group",
        "get_group",
        "update_group",
        "delete_group",
        "list_memberships",
        "create_membership",
        "delete_membership",
        "list_roles",
        "list_grants",
        "create_grant",
        "delete_grant",
    ] {
        let case = &operations[name];
        assert_eq!(case["passed"], true, "{name}");
        assert!(!case["native"].is_null());
        assert_eq!(case["public"], case["native"]);
        if !name.starts_with("list_") && !name.starts_with("get_") {
            assert_eq!(case["operation_state"], "completed");
            let history = case["native_history"].as_array().unwrap();
            if name == "delete_group" {
                assert_eq!(history.len(), 1);
                assert_eq!(case["native_actor_origin"], "native_deletion_event");
            } else {
                assert!(
                    history.is_empty(),
                    "The native schema supplies no such event: {name}"
                );
            }
            assert_eq!(case["operation_actor_id"], r["request_actor_id"]);
            if !case["native_actor_id"].is_null() {
                assert_eq!(case["native_actor_id"], r["request_actor_id"]);
            } else {
                assert_eq!(case["native_actor_origin"], "not_recorded_by_native_schema");
            }
            assert_eq!(case["duplicate_effects"], 0);
        }
    }
    assert_eq!(operations.len(), 17);
    assert_eq!(r["native_followup_edit"]["passed"], true);
}

#[test]
fn access_changes_reach_existing_sessions_and_cannot_escalate_privileges() {
    let r = support::run("access-effective-permissions");
    for case in [
        "grant_added",
        "grant_removed",
        "membership_added",
        "membership_removed",
        "identity_disabled",
    ] {
        let value = &r[case];
        assert!(value["existing_sessions"].as_array().unwrap().len() >= 2);
        assert_eq!(
            value["native_effective_access"],
            value["public_effective_access"]
        );
        assert_eq!(value["stale_authorized_reads"], 0);
    }
    for denied in [
        "researcher_admin_write",
        "group_self_promotion",
        "scope_escalation",
        "disabled_identity",
        "first_login_admin",
        "stale_revision",
        "missing_precondition",
        "changed_intent_replay",
    ] {
        let value = &r["denied"][denied];
        assert!(matches!(
            value["status"].as_u64(),
            Some(401 | 403 | 404 | 409 | 412 | 428)
        ));
        assert!(!value["native_before"].is_null());
        assert_eq!(value["native_before"], value["native_after"]);
        assert_eq!(value["successful_history_entries_added"], 0);
    }
}
