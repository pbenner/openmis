use openmis_domain::{
    authorization::{AccessContext, Denial, Grant, Identity, Resource, Role, Scope},
    entities::mutations::{Change, RecordClass, authorize_change, normalize_code},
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
                "POWER_USER" => Role::PowerUser,
                "USER" => Role::User,
                "OBSERVER" => Role::Observer,
                "ETL_SERVER" => Role::EtlServer,
                "DISABLED" => Role::Disabled,
                _ => panic!("Unknown fixture role"),
            },
            scope: match level {
                "INSTANCE" => Scope::Instance,
                "SPACE" => Scope::Space("3".into()),
                "PROJECT" => Scope::Project {
                    space_id: "3".into(),
                    project_id: "4".into(),
                },
                _ => panic!("Unknown fixture level"),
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
fn operation_role_thresholds_match_native_executable_annotations() {
    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/permission-observations.json"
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
        let kind = match row["kind"].as_str().unwrap() {
            "space" => RecordClass::Space,
            "project" => RecordClass::Project,
            "experiment" => RecordClass::Collection,
            "sample" => RecordClass::Object,
            "dataset" => RecordClass::Dataset,
            _ => unreachable!(),
        };
        let change = if row["action"] == "Create" {
            Change::Create
        } else {
            Change::Update
        };
        for role in roles {
            let expected = row["expanded_roles"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == role);
            assert_eq!(
                authorize_change(&context(role), kind, change, &resource(), 0).is_ok(),
                expected,
                "native operation {} / {role}",
                row["id"]
            );
        }
    }
}

#[test]
fn threshold_and_scope_must_be_satisfied_by_the_same_grant() {
    let mut access = context("SPACE_POWER_USER");
    access.grants[0].scope = Scope::Space("outside".into());
    access.grants.push(context("SPACE_USER").grants.remove(0));
    assert!(
        authorize_change(
            &access,
            RecordClass::Project,
            Change::Create,
            &resource(),
            0
        )
        .is_err()
    );
    assert!(
        authorize_change(
            &access,
            RecordClass::Dataset,
            Change::Update,
            &resource(),
            0
        )
        .is_err()
    );
    assert!(authorize_change(&access, RecordClass::Object, Change::Update, &resource(), 0).is_ok());
    access.identity.expires_at = Some(0);
    assert_eq!(
        authorize_change(&access, RecordClass::Object, Change::Create, &resource(), 0),
        Err(Denial::Unauthenticated)
    );
}

#[test]
fn internal_shared_and_disabled_project_authorization_remain_protected() {
    let mut access = context("PROJECT_ADMIN");
    access.project_authorization = false;
    assert!(
        authorize_change(
            &access,
            RecordClass::Project,
            Change::Update,
            &resource(),
            0
        )
        .is_err()
    );
    let shared = Resource {
        space_id: None,
        project_id: None,
        is_internal: false,
    };
    assert!(
        authorize_change(
            &context("SPACE_ADMIN"),
            RecordClass::Object,
            Change::Create,
            &shared,
            0
        )
        .is_err()
    );
    assert!(
        authorize_change(
            &context("INSTANCE_ADMIN"),
            RecordClass::Object,
            Change::Create,
            &shared,
            0
        )
        .is_ok()
    );
    let mut internal = resource();
    internal.is_internal = true;
    assert!(
        authorize_change(
            &context("INSTANCE_ADMIN"),
            RecordClass::Object,
            Change::Update,
            &internal,
            0
        )
        .is_err()
    );
    // A native space creator may have a qualifying role on an existing space.
    assert!(
        authorize_change(
            &context("SPACE_ADMIN"),
            RecordClass::Space,
            Change::Create,
            &shared,
            0
        )
        .is_ok()
    );
    assert!(
        authorize_change(
            &context("PROJECT_ADMIN"),
            RecordClass::Space,
            Change::Create,
            &shared,
            0
        )
        .is_err()
    );
}

#[test]
fn codes_follow_native_ascii_grammar_and_uppercase_without_silent_repair() {
    assert_eq!(
        normalize_code("sample.lower-1_a").unwrap(),
        "SAMPLE.LOWER-1_A"
    );
    for invalid in [
        "",
        " leading",
        "trailing ",
        "with/slash",
        "with:colon",
        "ümlaut",
        "nul\0",
    ] {
        assert!(normalize_code(invalid).is_err());
    }
    assert!(normalize_code(&"a".repeat(256)).is_ok());
    assert!(normalize_code(&"a".repeat(257)).is_err());
}
