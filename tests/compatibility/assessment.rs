use openmis_compatibility::assessment::{
    Assessment, AssessmentState, InstallationObservation, Profile,
};

fn candidate() -> (Profile, InstallationObservation) {
    let profile = Profile::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/compatibility-profile.json"
    ))
    .unwrap();
    let observation = InstallationObservation::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/assessment-observation.json"
    ))
    .unwrap();
    (profile, observation)
}

#[test]
fn local_native_patch_has_distinct_artifact_identity_and_no_implicit_qualification() {
    let patched = Profile::from_json(include_bytes!(
        "../../fixtures/openbis-7.0.0/compatibility-profile.patched.json"
    ))
    .unwrap();
    let (original, mut observed) = candidate();
    assert_ne!(patched.id, original.id);
    assert_ne!(
        patched.artifacts.server_sha256,
        original.artifacts.server_sha256
    );
    assert_eq!(
        patched.artifacts.bundle_sha256,
        original.artifacts.bundle_sha256
    );
    assert!(patched.acceptance.is_empty());
    assert_eq!(
        Assessment::evaluate(&patched, &observed).unwrap().state,
        AssessmentState::Incompatible
    );
    // Controlled policy input: this is not a collected installation observation.
    observed.adapter_revision = patched.adapter_revision.clone();
    observed.artifacts.server_sha256 = patched.artifacts.server_sha256.clone();
    observed.services.get_mut("as").unwrap().artifact_sha256 =
        patched.required_services["as"].clone();
    let assessment = Assessment::evaluate(&patched, &observed).unwrap();
    assert_eq!(assessment.state, AssessmentState::Incomplete);
    assert!(assessment.certified_capabilities.is_empty());
    assert_eq!(
        Assessment::evaluate(&original, &observed).unwrap().state,
        AssessmentState::Incompatible
    );
}

#[test]
fn core_records_qualification_is_explicit_and_cannot_reuse_full_product_receipts() {
    use openmis_compatibility::assessment::AcceptanceReceipt;
    let (candidate, observed) = candidate();
    let mut value = serde_json::to_value(&candidate).unwrap();
    value["qualification_scope"] = serde_json::json!("core_records");
    value["certified_capabilities"] = serde_json::json!(["native.records"]);
    let cases = [
        "US1-C01", "US1-C02", "US1-C03", "US1-C04", "US1-C14", "US1-C15", "US1-C16",
    ];
    value["required_acceptance"] = serde_json::json!(cases);
    let mut core = Profile::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(
        Assessment::evaluate(&core, &observed).unwrap().state,
        AssessmentState::Incomplete
    );
    // Controlled policy inputs only. No test receipt is exported as qualification.
    for case in cases {
        core.acceptance.insert(
            case.into(),
            AcceptanceReceipt {
                passed: true,
                artifact_sha256: "a".repeat(64),
                adapter_revision: core.adapter_revision.clone(),
                bundle_sha256: core.artifacts.bundle_sha256.clone(),
                schema_revision: core.schema_revision.clone(),
            },
        );
    }
    let report = Assessment::evaluate(&core, &observed).unwrap();
    assert_eq!(report.state, AssessmentState::Compatible);
    assert_eq!(
        serde_json::to_value(&report).unwrap()["qualification_scope"],
        "core_records"
    );
    let mut invalid = serde_json::to_value(&core).unwrap();
    invalid
        .as_object_mut()
        .unwrap()
        .remove("qualification_scope");
    assert!(
        Profile::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err(),
        "Omitting scope must retain the full acceptance gate"
    );
    invalid = serde_json::to_value(&core).unwrap();
    invalid["certified_capabilities"] = serde_json::json!(["native.records", "native.files.write"]);
    assert!(Profile::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
    core.acceptance.remove("US1-C03");
    core.acceptance.insert(
        "C03".into(),
        AcceptanceReceipt {
            passed: true,
            artifact_sha256: "a".repeat(64),
            adapter_revision: core.adapter_revision.clone(),
            bundle_sha256: core.artifacts.bundle_sha256.clone(),
            schema_revision: core.schema_revision.clone(),
        },
    );
    assert_eq!(
        Assessment::evaluate(&core, &observed).unwrap().state,
        AssessmentState::Incomplete
    );
}
#[test]
fn candidate_preserves_unknown_source_and_requires_acceptance_before_certification() {
    let (p, o) = candidate();
    let report = Assessment::evaluate(&p, &o).unwrap();
    assert_eq!(report.state, AssessmentState::Incomplete);
    assert!(report.source_commit.is_none());
    assert!(
        report
            .issues
            .iter()
            .all(|i| i.category == "acceptance-evidence")
    );
    assert!(report.certified_capabilities.is_empty());
}
#[test]
fn every_unsupported_profile_has_a_specific_nondestructive_diagnostic() {
    let (p, o) = candidate();
    for (category, change) in [
        ("release-artifact", 0),
        ("runtime", 1),
        ("schema-version", 2),
        ("extra-native-object", 3),
        ("storage-identity", 4),
        ("unimplemented-behavior", 5),
        ("residual-materials", 6),
        ("required-service", 7),
    ] {
        let mut observed = o.clone();
        match change {
            0 => observed.artifacts.bundle_sha256 = "0".repeat(64),
            1 => observed.runtime.java_version = "unverified-runtime".into(),
            2 => observed.databases.get_mut("main").unwrap().revision = "999".into(),
            3 => {
                observed
                    .databases
                    .get_mut("main")
                    .unwrap()
                    .catalog
                    .get_mut("relations")
                    .unwrap()
                    .sha256 = "0".repeat(64)
            }
            4 => observed.stores[0].observed_uuid = "different-storage".into(),
            5 => {
                observed
                    .required_behaviors
                    .insert("unknown:validator".into());
            }
            6 => {
                observed
                    .databases
                    .get_mut("main")
                    .unwrap()
                    .residual_materials
                    .insert("public.materials".into());
            }
            7 => {
                observed.services.remove("afs");
            }
            _ => unreachable!(),
        }
        let report = Assessment::evaluate(&p, &observed).unwrap();
        assert_eq!(report.state, AssessmentState::Incompatible, "{category}");
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.category == category && !i.remediation.is_empty()),
            "{category}"
        );
        assert!(report.certified_capabilities.is_empty());
    }
}
#[test]
fn malformed_inputs_do_not_become_a_successful_empty_assessment() {
    assert!(Profile::from_json(b"{}").is_err());
    assert!(InstallationObservation::from_json(b"{}").is_err());
    let (p, mut o) = candidate();
    o.databases.clear();
    let report = Assessment::evaluate(&p, &o).unwrap();
    assert_eq!(report.state, AssessmentState::Incomplete);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.category == "missing-evidence")
    );
}

#[test]
fn known_source_requires_artifact_linked_evidence_and_contradictions_are_rejected() {
    use openmis_compatibility::assessment::VerifiedSource;
    let (mut p, mut o) = candidate();
    p.source = Some(VerifiedSource {
        commit: "a".repeat(40),
        bundle_sha256: p.artifacts.bundle_sha256.clone(),
        evidence_sha256: "b".repeat(64),
    });
    // Missing source identity alone remains an incomplete-evidence candidate.
    assert_eq!(
        Assessment::evaluate(&p, &o).unwrap().state,
        AssessmentState::Incomplete
    );
    o.source = Some(VerifiedSource {
        commit: "c".repeat(40),
        bundle_sha256: p.artifacts.bundle_sha256.clone(),
        evidence_sha256: "d".repeat(64),
    });
    let report = Assessment::evaluate(&p, &o).unwrap();
    assert_eq!(report.state, AssessmentState::Incompatible);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.category == "known-source-contradiction")
    );
    p.source = None;
    o.source.as_mut().unwrap().bundle_sha256 = "e".repeat(64);
    assert!(
        Assessment::evaluate(&p, &o)
            .unwrap()
            .issues
            .iter()
            .any(|i| i.category == "known-source-contradiction")
    );
}

#[test]
fn only_complete_current_test_receipts_exercise_the_compatible_branch() {
    use openmis_compatibility::assessment::AcceptanceReceipt;
    let (mut p, o) = candidate();
    // Synthetic policy inputs only: these are never written to a release manifest.
    for case in p.required_acceptance.clone() {
        p.acceptance.insert(
            case,
            AcceptanceReceipt {
                passed: true,
                artifact_sha256: "a".repeat(64),
                adapter_revision: p.adapter_revision.clone(),
                bundle_sha256: p.artifacts.bundle_sha256.clone(),
                schema_revision: p.schema_revision.clone(),
            },
        );
    }
    let report = Assessment::evaluate(&p, &o).unwrap();
    assert_eq!(report.state, AssessmentState::Compatible);
    assert_eq!(report.certified_capabilities, p.certified_capabilities);
    assert!(report.source_commit.is_none());
    p.acceptance.get_mut("C01").unwrap().adapter_revision = "b".repeat(64);
    let report = Assessment::evaluate(&p, &o).unwrap();
    assert_eq!(report.state, AssessmentState::Incomplete);
    assert!(report.certified_capabilities.is_empty());
    let (mut p, mut o) = candidate();
    p.databases
        .get_mut("main")
        .unwrap()
        .catalog
        .get_mut("relations")
        .unwrap()
        .sha256 = "c".repeat(64);
    assert!(Assessment::evaluate(&p, &o).is_err());
    let (p, _) = candidate();
    o.adapter_revision = "d".repeat(64);
    assert!(
        Assessment::evaluate(&p, &o)
            .unwrap()
            .issues
            .iter()
            .any(|i| i.category == "adapter-version")
    );
}

#[test]
fn sequence_positions_and_ownership_are_separate_from_schema_shape() {
    use openmis_compatibility::assessment::catalog::fingerprint;
    let a = serde_json::json!({"sequencename":"native_sequence","last_value":12,"sequenceowner":"original_owner","increment_by":1});
    let b = serde_json::json!({"sequencename":"native_sequence","last_value":9000001,"sequenceowner":"current_owner","increment_by":1});
    assert_eq!(
        fingerprint("sequences", std::slice::from_ref(&a)).unwrap(),
        fingerprint("sequences", &[b]).unwrap()
    );
    let mut changed = a.clone();
    changed["increment_by"] = serde_json::json!(2);
    assert_ne!(
        fingerprint("sequences", &[a]).unwrap(),
        fingerprint("sequences", &[changed]).unwrap()
    );
}

#[test]
fn internal_trigger_oid_names_do_not_mask_trigger_behavior_changes() {
    use openmis_compatibility::assessment::catalog::fingerprint;
    let trigger = |id: u32, internal: bool| serde_json::json!({"name":format!("RI_ConstraintTrigger_a_{id}"),"internal":internal,"constraint_name":"native_fk","enabled":"O","schema":"public","relation":"native_parent","definition":format!("CREATE CONSTRAINT TRIGGER \"RI_ConstraintTrigger_a_{id}\" AFTER DELETE ON public.native_parent FROM native_child NOT DEFERRABLE INITIALLY IMMEDIATE FOR EACH ROW EXECUTE FUNCTION \"RI_FKey_noaction_del\"()")});
    assert_eq!(
        fingerprint("triggers", &[trigger(12, true)]).unwrap(),
        fingerprint("triggers", &[trigger(123456, true)]).unwrap()
    );
    assert_ne!(
        fingerprint("triggers", &[trigger(12, false)]).unwrap(),
        fingerprint("triggers", &[trigger(123456, false)]).unwrap()
    );
    let mut disabled = trigger(12, true);
    disabled["enabled"] = serde_json::json!("D");
    assert_ne!(
        fingerprint("triggers", &[trigger(12, true)]).unwrap(),
        fingerprint("triggers", &[disabled]).unwrap()
    );
    let mut wrong = trigger(12, true);
    wrong["definition"] = serde_json::json!(
        wrong["definition"]
            .as_str()
            .unwrap()
            .replace("RI_FKey_noaction_del", "RI_FKey_cascade_del")
    );
    assert_ne!(
        fingerprint("triggers", &[trigger(12, true)]).unwrap(),
        fingerprint("triggers", &[wrong]).unwrap()
    );
}
