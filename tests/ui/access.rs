//! US7 access administration must execute real actions in both graphical clients.
#[path = "../support/desktop.rs"]
mod support;

#[test]
fn administrators_manage_effective_access_in_browser_and_packaged_desktop() {
    let report = support::parity("access-administration");
    let observed = &report["observations"];
    assert_eq!(
        observed["implemented"], true,
        "US7 cannot accept the US6 unavailable-page check"
    );
    assert_eq!(observed["administration_pass_claimed"], true);
    for action in [
        "identity",
        "group",
        "membership",
        "role",
        "grant",
        "revocation",
    ] {
        assert_eq!(
            observed[action]["public_readback_matches"], true,
            "{action}"
        );
        assert_eq!(
            observed[action]["unauthorized_action_denied"], true,
            "{action}"
        );
    }
    assert_eq!(observed["keyboard_actions_operable"], true);
    assert_eq!(observed["zoom_scale"], "2");
    assert_eq!(observed["validation_preserves_input"], true);
    assert_eq!(observed["pending_never_reported_as_completed"], true);
    assert_eq!(observed["revoked_sessions_clear_restricted_data"], true);
}
