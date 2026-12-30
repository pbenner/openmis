//! Expectations are retained observations of the patched native API, not Rust output.
use openmis_compatibility::openbis_7_0::bam_behaviors::{date_range, supports_rule};
use openmis_domain::metadata::definitions::BehaviorReference;
use serde_json::Value;

fn observations() -> Value {
    serde_json::from_str(include_str!(
        "../../fixtures/metadata/bam-date-range-observations.json"
    ))
    .unwrap()
}

#[test]
fn date_range_matches_native_rendering_in_create_and_update_mode() {
    let evidence = observations();
    let cases = evidence["observations"].as_array().unwrap();
    assert_eq!(cases.len(), 28);
    for case in cases {
        let actual = date_range(
            case["input"]["start"].as_str(),
            case["input"]["end"].as_str(),
        )
        .unwrap();
        assert_eq!(actual, case["native_error"].as_str(), "{}", case["id"]);
        let rendered = date_range(
            case["rendered"]["start"].as_str(),
            case["rendered"]["end"].as_str(),
        )
        .unwrap();
        assert_eq!(actual, rendered);
        assert_eq!(case["requested_validations"].as_array().unwrap().len(), 0);
    }
}

#[test]
fn unsupported_timestamp_encodings_are_not_silently_compared_as_text() {
    for invalid in ["tomorrow", "", "2024-01-01T00:00:00.001Z", "2024-01-01"] {
        assert!(date_range(Some(invalid), None).is_err());
    }
}

#[test]
fn matching_names_and_self_declared_digests_cannot_enable_unverified_code() {
    let evidence = observations();
    let rule = BehaviorReference {
        id: evidence["stored_rule"]["name"].as_str().unwrap().into(),
        technical_id: 1,
        kind: "ENTITY_VALIDATION".into(),
        entity_kind: Some("EXPERIMENT".into()),
        plugin_type: "JYTHON".into(),
        description: None,
        source: "def validate(e, n): return None".into(),
        source_sha256: evidence["source_sha256"].as_str().unwrap().into(),
        revision: "test".into(),
        available: true,
    };
    assert!(!supports_rule(&rule));
    let mut verified = rule.clone();
    verified.source = include_str!("../../fixtures/metadata/date_range_validation.py").into();
    assert!(supports_rule(&verified));
    for field in [
        "name",
        "source",
        "digest",
        "kind",
        "plugin",
        "entity",
        "available",
    ] {
        let mut changed = verified.clone();
        match field {
            "name" => changed.id.push('x'),
            "source" => changed.source.push('\n'),
            "digest" => changed.source_sha256 = "0".repeat(64),
            "kind" => changed.kind = "DYNAMIC_PROPERTY".into(),
            "plugin" => changed.plugin_type = "PREDEPLOYED".into(),
            "entity" => changed.entity_kind = Some("SAMPLE".into()),
            "available" => changed.available = false,
            _ => unreachable!(),
        }
        assert!(!supports_rule(&changed), "{field}");
    }
}
