use openmis_domain::{
    authorization::{AccessContext, Grant, Identity, Resource, Role, Scope},
    entities::{
        lifecycle::{DeletionReason, ReasonError},
        mutations::{Change, RecordClass, authorize_change},
    },
};
fn context(name: &str) -> AccessContext {
    let (level, code) = name.split_once('_').unwrap();
    AccessContext {
        identity: Identity {
            id: "2".into(),
            user_name: "fixture".into(),
            active: true,
            expires_at: None,
        },
        project_authorization: true,
        grants: vec![Grant {
            role: match code {
                "ADMIN" => Role::Admin,
                "ETL_SERVER" => Role::EtlServer,
                "POWER_USER" => Role::PowerUser,
                "USER" => Role::User,
                "OBSERVER" => Role::Observer,
                "DISABLED" => Role::Disabled,
                _ => unreachable!(),
            },
            scope: match level {
                "INSTANCE" => Scope::Instance,
                "SPACE" => Scope::Space("3".into()),
                "PROJECT" => Scope::Project {
                    space_id: "3".into(),
                    project_id: "4".into(),
                },
                _ => unreachable!(),
            },
        }],
    }
}
fn resource() -> Resource {
    Resource {
        space_id: Some("3".into()),
        project_id: Some("4".into()),
        is_internal: false,
    }
}
#[test]
fn lifecycle_role_thresholds_match_native_annotations_and_hierarchy() {
    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/lifecycle-permission-observations.json"
    ))
    .unwrap();
    let roles = [
        "INSTANCE_ADMIN",
        "INSTANCE_ETL_SERVER",
        "INSTANCE_OBSERVER",
        "INSTANCE_DISABLED",
        "SPACE_ADMIN",
        "SPACE_POWER_USER",
        "SPACE_USER",
        "SPACE_OBSERVER",
        "SPACE_ETL_SERVER",
        "PROJECT_ADMIN",
        "PROJECT_POWER_USER",
        "PROJECT_USER",
        "PROJECT_OBSERVER",
    ];
    for row in cases.as_array().unwrap() {
        let kinds = match row["kind"].as_str().unwrap() {
            "space" => vec![RecordClass::Space],
            "project" => vec![RecordClass::Project],
            "experiment" => vec![RecordClass::Collection],
            "sample" => vec![RecordClass::Object],
            "dataset" => vec![RecordClass::Dataset],
            "deletion" => vec![
                RecordClass::Collection,
                RecordClass::Object,
                RecordClass::Dataset,
            ],
            _ => unreachable!(),
        };
        let change = match row["action"].as_str().unwrap() {
            "Delete" => Change::Delete,
            "Revert" => Change::Restore,
            "Archive" => Change::Archive,
            "Unarchive" => Change::Unarchive,
            _ => unreachable!(),
        };
        for kind in kinds {
            for role in roles {
                let expected = row["expanded_roles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r == role);
                assert_eq!(
                    authorize_change(&context(role), kind, change, &resource(), 0).is_ok(),
                    expected,
                    "{} {kind:?} {role}",
                    row["id"]
                );
            }
        }
    }
}
#[test]
fn lifecycle_thresholds_do_not_mix_grants_or_authorize_inapplicable_actions() {
    let mut access = context("SPACE_POWER_USER");
    access.grants[0].scope = Scope::Space("elsewhere".into());
    access.grants.push(context("SPACE_USER").grants.remove(0));
    assert!(
        authorize_change(&access, RecordClass::Object, Change::Delete, &resource(), 0).is_err()
    );
    assert!(
        authorize_change(
            &access,
            RecordClass::Dataset,
            Change::Archive,
            &resource(),
            0
        )
        .is_err()
    );
    assert!(
        authorize_change(
            &access,
            RecordClass::Dataset,
            Change::Unarchive,
            &resource(),
            0
        )
        .is_ok()
    );
    assert!(
        authorize_change(
            &access,
            RecordClass::Dataset,
            Change::Restore,
            &resource(),
            0
        )
        .is_ok()
    );
    for (kind, change) in [
        (RecordClass::Space, Change::Restore),
        (RecordClass::Project, Change::Restore),
        (RecordClass::Object, Change::Archive),
        (RecordClass::Collection, Change::Unarchive),
    ] {
        assert!(
            authorize_change(&context("INSTANCE_ADMIN"), kind, change, &resource(), 0).is_err()
        );
    }
}
#[test]
fn deletion_reason_preserves_native_empty_and_unicode_length_rules() {
    assert_eq!(DeletionReason::parse(None), Err(ReasonError::Missing));
    for text in ["".to_owned(), "  reason\n".to_owned(), "🧪".repeat(2000)] {
        assert_eq!(
            DeletionReason::parse(Some(text.clone())).unwrap().as_str(),
            text
        );
    }
    for text in ["\0".to_owned(), "x".repeat(2001), "🧪".repeat(2001)] {
        assert_eq!(DeletionReason::parse(Some(text)), Err(ReasonError::Invalid));
    }
}
