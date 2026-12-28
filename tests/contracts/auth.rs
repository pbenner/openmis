//! T018 security boundary requirements, defined before the T020–T022 adapters.
//! Native/provider integration and persistent sessions supplement these deterministic
//! policy tests; a synthetic identity here is not an authenticated HTTP credential.
use openmis_domain::authorization::{
    AccessContext, Action, Denial, Grant, Identity, Resource, Role, Scope, authorize,
    authorize_visible, operation_visible,
};
use openmis_server::auth::{
    providers::{IdentityBinding, MappingError, map_identity},
    sessions::{CsrfContext, SessionMode, SessionRecord, validate_csrf},
};

const NOW: i64 = 1_800_000_000;
fn identity() -> Identity {
    Identity {
        id: "native-17".into(),
        user_name: "researcher".into(),
        active: true,
        expires_at: None,
    }
}
fn context() -> AccessContext {
    AccessContext {
        identity: identity(),
        grants: vec![Grant {
            role: Role::Observer,
            scope: Scope::Space("space-a".into()),
        }],
        project_authorization: true,
    }
}
fn resource(space: &str, project: Option<&str>) -> Resource {
    Resource {
        space_id: Some(space.into()),
        project_id: project.map(str::to_owned),
        is_internal: false,
    }
}
fn session(mode: SessionMode) -> SessionRecord {
    SessionRecord {
        id: "session-1".into(),
        identity_id: "native-17".into(),
        provider_id: "institution".into(),
        expires_at: NOW + 60,
        revoked_at: None,
        mode,
    }
}

#[test]
fn provider_subject_maps_only_to_an_explicit_existing_native_identity() {
    let binding = IdentityBinding {
        provider_id: "institution".into(),
        subject: "subject-123".into(),
        native_user_name: "researcher".into(),
    };
    let users = [identity()];
    let bindings = [binding.clone()];
    assert_eq!(
        map_identity("institution", "subject-123", &bindings, &users, NOW)
            .unwrap()
            .id,
        "native-17"
    );
    assert_eq!(
        map_identity("different-provider", "subject-123", &bindings, &users, NOW),
        Err(MappingError::Unmapped)
    );
    assert_eq!(
        map_identity("institution", "researcher", &bindings, &users, NOW),
        Err(MappingError::Unmapped)
    );
    assert_eq!(
        map_identity("institution", "subject-123", &bindings, &[], NOW),
        Err(MappingError::Unmapped)
    );
    assert_eq!(
        map_identity(
            "institution",
            "subject-123",
            &[binding.clone(), binding],
            &users,
            NOW
        ),
        Err(MappingError::Ambiguous)
    );
}

#[test]
fn first_login_never_creates_a_native_identity_or_implicit_administrator() {
    assert_eq!(
        map_identity("institution", "first-user", &[], &[], NOW),
        Err(MappingError::Unmapped)
    );
    let mut access = context();
    access.grants.clear();
    assert!(authorize(&access, Action::Read, &resource("space-a", None), NOW).is_err());
    assert!(
        authorize(
            &access,
            Action::ManagePermissions,
            &resource("space-a", None),
            NOW
        )
        .is_err()
    );
}

#[test]
fn expired_or_disabled_native_identity_cannot_obtain_or_reuse_a_session() {
    let mut user = identity();
    let bindings = [IdentityBinding {
        provider_id: "institution".into(),
        subject: "subject-123".into(),
        native_user_name: "researcher".into(),
    }];
    user.active = false;
    assert!(
        map_identity(
            "institution",
            "subject-123",
            &bindings,
            &[user.clone()],
            NOW
        )
        .is_err()
    );
    assert!(session(SessionMode::Bearer).validate(&user, NOW).is_err());
    user.active = true;
    user.expires_at = Some(NOW);
    assert!(
        map_identity(
            "institution",
            "subject-123",
            &bindings,
            &[user.clone()],
            NOW
        )
        .is_err()
    );
    assert!(session(SessionMode::Bearer).validate(&user, NOW).is_err());
}

#[test]
fn sessions_expire_at_the_boundary_and_revocation_takes_effect_immediately() {
    let user = identity();
    let mut session = session(SessionMode::Bearer);
    assert!(session.validate(&user, NOW).is_ok());
    assert!(session.validate(&user, NOW + 60).is_err());
    session.revoked_at = Some(NOW);
    assert!(session.validate(&user, NOW).is_err());
    session.revoked_at = None;
    let mut other = user;
    other.id = "another-native-user".into();
    assert!(session.validate(&other, NOW).is_err());
}

#[test]
fn cookie_mutations_require_both_exact_origin_and_csrf_token() {
    let mut context = CsrfContext {
        mode: SessionMode::Cookie,
        mutation: true,
        expected_origin: "https://research.example",
        origin: Some("https://research.example"),
        expected_token: "session-csrf",
        supplied_token: Some("session-csrf"),
    };
    assert!(validate_csrf(&context).is_ok());
    context.origin = None;
    assert!(validate_csrf(&context).is_err());
    context.origin = Some("https://research.example.attacker.invalid");
    assert!(validate_csrf(&context).is_err());
    context.origin = Some("https://research.example");
    for token in [None, Some(""), Some("wrong"), Some("session-csrf-extra")] {
        context.supplied_token = token;
        assert!(validate_csrf(&context).is_err());
    }
    context.mode = SessionMode::Bearer;
    context.origin = None;
    context.supplied_token = None;
    assert!(validate_csrf(&context).is_ok());
    context.mode = SessionMode::Cookie;
    context.mutation = false;
    assert!(validate_csrf(&context).is_ok());
}

#[test]
fn scope_and_current_grants_control_reads_and_writes() {
    let mut access = context();
    let own = resource("space-a", Some("project-a"));
    assert!(authorize(&access, Action::Read, &own, NOW).is_ok());
    assert!(authorize(&access, Action::Write, &own, NOW).is_err());
    assert!(authorize(&access, Action::Read, &resource("space-b", None), NOW).is_err());
    access.grants.clear();
    assert!(authorize(&access, Action::Read, &own, NOW).is_err());
    access.grants.push(Grant {
        role: Role::Observer,
        scope: Scope::Project {
            space_id: "space-a".into(),
            project_id: "project-a".into(),
        },
    });
    assert!(authorize(&access, Action::Read, &own, NOW).is_ok());
    assert!(
        authorize(
            &access,
            Action::Read,
            &resource("space-a", Some("project-b")),
            NOW
        )
        .is_err()
    );
    access.project_authorization = false;
    assert!(authorize(&access, Action::Read, &own, NOW).is_err());
}

#[test]
fn hidden_records_and_relationship_targets_are_indistinguishable_from_missing() {
    let access = context();
    let hidden = resource("space-b", None);
    let missing = authorize_visible(&access, None, Action::Read, NOW).unwrap_err();
    let denied = authorize_visible(&access, Some(&hidden), Action::Read, NOW).unwrap_err();
    assert_eq!(missing, Denial::NotFound);
    assert_eq!(missing, denied);
    assert!(!denied.to_string().contains("space-b"));
    // Visible read access does not confer mutation privileges.
    assert_eq!(
        authorize_visible(
            &access,
            Some(&resource("space-a", None)),
            Action::Write,
            NOW
        ),
        Err(Denial::Forbidden)
    );
}

#[test]
fn protected_resources_are_not_writable_through_general_record_operations() {
    let mut access = context();
    access.grants = vec![Grant {
        role: Role::Admin,
        scope: Scope::Instance,
    }];
    let mut internal = resource("space-a", None);
    internal.is_internal = true;
    assert!(authorize(&access, Action::Write, &internal, NOW).is_err());
}

#[test]
fn operation_results_require_ownership_and_current_target_access() {
    let mut access = context();
    let own = resource("space-a", None);
    assert!(operation_visible(
        &access,
        "native-17",
        std::slice::from_ref(&own),
        NOW
    ));
    assert!(!operation_visible(
        &access,
        "other-user",
        std::slice::from_ref(&own),
        NOW
    ));
    assert!(!operation_visible(
        &access,
        "native-17",
        &[resource("space-b", None)],
        NOW
    ));
    access.grants.clear();
    assert!(!operation_visible(
        &access,
        "native-17",
        std::slice::from_ref(&own),
        NOW
    ));
    access.grants.push(Grant {
        role: Role::Admin,
        scope: Scope::Instance,
    });
    assert!(operation_visible(&access, "other-user", &[own], NOW));
    access.identity.active = false;
    assert!(!operation_visible(&access, "other-user", &[], NOW));
}
