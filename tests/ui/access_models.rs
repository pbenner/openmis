//! Administration must preserve native profile values and bind changes to a revision.
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use openmis_ui::access::{IdentityEdit, grant_request};

#[test]
fn unrelated_profile_edits_preserve_native_empty_and_legacy_emails() {
    for email in ["", "historical value"] {
        let identity = dto::Identity {
            id: dto::Id("12".into()),
            revision: dto::Revision("native-r1".into()),
            user_name: "researcher".into(),
            display_name: "Researcher".into(),
            active: true,
            email: Presence::Present(Nullable::Value(email.into())),
            provider_id: Presence::Missing,
            provider_subject: Presence::Missing,
        };
        let mut edit = IdentityEdit::new(identity.clone());
        edit.display_name = "Updated name".into();
        let patch = edit.patch().unwrap();
        assert_eq!(patch.email, Presence::Missing);
        assert_eq!(patch.active, Presence::Missing);
        assert_eq!(edit.original.revision, identity.revision);
        edit.email.clear();
        edit.email_changed = true;
        assert_eq!(
            edit.patch().unwrap().email,
            Presence::Present(Nullable::Null)
        );
    }
}

#[test]
fn grant_builder_requires_explicit_supported_scope_and_destination() {
    let role = dto::RoleDefinition {
        code: "USER".into(),
        description: "Use records".into(),
        actions: vec![],
        supported_scopes: vec![
            dto::RoleDefinitionSupportedScopesItem::Space,
            dto::RoleDefinitionSupportedScopesItem::Project,
        ],
    };
    let subject = dto::Subject {
        kind: dto::SubjectKind::Identity,
        id: dto::Id("12".into()),
    };
    assert!(grant_request(subject.clone(), &role, "instance", "").is_err());
    assert!(grant_request(subject.clone(), &role, "space", "").is_err());
    assert!(grant_request(subject.clone(), &role, "unknown", "S").is_err());
    let request = grant_request(subject, &role, "space", "SPACE").unwrap();
    assert_eq!(
        request.scope,
        dto::AccessScope::Space {
            entity_id: dto::Id("SPACE".into())
        }
    );
}

#[test]
fn a_rebuilding_destination_list_is_not_a_complete_empty_directory() {
    let mut page = dto::PageInfo {
        has_more: false,
        next_cursor: Nullable::Null,
        index_status: Presence::Missing,
        index_generation: Presence::Missing,
    };
    assert!(openmis_ui::records::listing_readiness_notice(&page).is_none());
    for status in [
        dto::PageInfoIndexStatus::Rebuilding,
        dto::PageInfoIndexStatus::Unavailable,
    ] {
        page.index_status = Presence::Present(status);
        assert!(openmis_ui::records::listing_readiness_notice(&page).is_some());
    }
    page.index_status = Presence::Present(dto::PageInfoIndexStatus::Ready);
    assert!(openmis_ui::records::listing_readiness_notice(&page).is_none());
}

#[test]
fn deletion_receipts_match_the_access_kind_and_exact_selected_identity() {
    let entry = openmis_ui::access::Entry::Membership(dto::Membership {
        id: dto::Id("17:12".into()),
        revision: dto::Revision("r1".into()),
        group_id: dto::Id("TEAM".into()),
        identity_id: dto::Id("12".into()),
    });
    let mut result = dto::DeletionResult {
        target_type: "membership".into(),
        target_id: dto::Id("17:12".into()),
        purged: true,
    };
    assert!(entry.matches_deletion(&result));
    result.target_id = dto::Id("17:13".into());
    assert!(!entry.matches_deletion(&result));
    result.target_id = dto::Id("17:12".into());
    result.target_type = "grant".into();
    assert!(!entry.matches_deletion(&result));
    result.target_type = "membership".into();
    result.purged = false;
    assert!(!entry.matches_deletion(&result));
}
