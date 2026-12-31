"""Missing human/native evidence and corrupted receipts must prevent release success."""

import importlib
import json
from copy import deepcopy
from pathlib import Path

import pytest


@pytest.fixture
def acceptance(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("acceptance_evidence")


def test_registry_covers_every_normative_requirement_and_four_client_operations(acceptance):
    root = Path(__file__).parents[1]
    registry = acceptance.registry(root)
    assert len(registry["requirements"]) == 98
    assert len(registry["required_clients"]) == 4
    assert "usability" in registry["requirements"]["SC-004"]["gates"]
    assert "performance" in registry["requirements"]["SC-013"]["gates"]


def test_missing_gate_is_unrun_and_never_promoted_by_other_passes(acceptance, tmp_path):
    gate = acceptance.gate(tmp_path, {"path": "missing.json", "validator": "usability"})
    assert gate["state"] == "unrun"
    assert acceptance.combine(["passed", gate["state"]]) == "unrun"
    assert acceptance.combine(["passed", "failed", "unrun"]) == "failed"


def test_changed_underlying_artifact_invalidates_a_passed_summary(acceptance, tmp_path):
    data = tmp_path / "observed.json"
    data.write_text('{"state":"passed"}')
    report = {"evidence": {"observed.json": acceptance.digest(data)}}
    assert acceptance.references(tmp_path, report) == 1
    data.write_text('{"state":"failed"}')
    with pytest.raises(ValueError, match="digest"):
        acceptance.references(tmp_path, report)


def test_blank_observation_materials_are_not_human_evidence(acceptance):
    root = Path(__file__).parents[1]
    template = json.loads((root / "docs/usability/session-template.json").read_text())
    with pytest.raises(ValueError):
        acceptance.usability({"participants": [template] * 10, "stewards": [template]})


def test_local_or_reduced_load_report_cannot_qualify_reference_performance(acceptance):
    with pytest.raises(ValueError):
        acceptance.performance({"state": "passed", "reference_environment_verified": False})


def test_repeated_case_cannot_fill_a_missing_requirement(acceptance):
    with pytest.raises(ValueError):
        acceptance.exact_checks(
            [{"id": "Q01", "state": "passed"}, {"id": "Q01", "state": "passed"}],
            {"Q01", "Q02"},
        )


def test_archive_relative_assets_are_bound_by_the_retained_package(acceptance, tmp_path):
    package = tmp_path / "app.deb"
    package.write_bytes(b"controlled package bytes")
    receipt = {
        "package": {"file": package.name, "sha256": acceptance.digest(package)},
        "assets": [{"path": "index.html", "sha256": "a" * 64}],
    }
    manifest = tmp_path / "manifest.json"
    manifest.write_text(json.dumps(receipt))
    row = {"manifest": manifest.name, "sha256": acceptance.digest(manifest), "receipt": receipt}
    assert acceptance.references(tmp_path, row) == 2
    package.write_bytes(b"changed bytes")
    with pytest.raises(ValueError, match="digest"):
        acceptance.references(tmp_path, row)


def scoring_fixture():
    # Controlled unit data only: never written as an acceptance artifact.
    common = {
        "format": "openmis.usability-observation/1",
        "state": "observed",
        "evaluation_id": "unit-scoring-only",
        "consent_recorded_separately": True,
        "observer_verified": True,
        "independent_scoring_reviewed": True,
        "build_manifest_sha256": "a" * 64,
        "seed_manifest_sha256": "b" * 64,
    }
    people = []
    for index in range(10):
        people.append(
            {
                **common,
                "participant_code": f"unit-{index}",
                "role": "researcher",
                "new_to_openmis": index < 8,
                "introduction_seconds": 600,
                "ease_rating_1_to_5": 4 if index < 8 else 3,
                "researcher_create_and_link": {
                    "started_monotonic_ns": 0,
                    "finished_monotonic_ns": 200_000_000_000,
                    "elapsed_seconds": 200,
                    "facilitator_assistance": False,
                    "state": "passed",
                    "valid_record_verified": index < 9,
                    "correct_relation_verified": True,
                    "terminal_receipt_ids": ["unit-op"],
                    "record_id": "unit-record",
                    "relation_id": "unit-relation",
                },
                "researcher_find_and_open": {
                    "started_monotonic_ns": 0,
                    "finished_monotonic_ns": 40_000_000_000,
                    "elapsed_seconds": 40,
                    "facilitator_assistance": False,
                    "state": "passed",
                    "correct_dataset_visibly_open": index < 9,
                    "dataset_id": "unit-dataset",
                    "record_id": "unit-record",
                },
            }
        )
    steward = {
        **common,
        "participant_code": "unit-steward",
        "role": "steward",
        "steward": {
            "state": "passed",
            "publication_elapsed_seconds": 899,
            "code_written": False,
            "workflow_and_bam_bindings_verified": True,
            "process_revision": "unit-process",
            "proposal_revision": "unit-proposal",
            "proposal_elapsed_seconds": 240,
            "review_package_sha256": "c" * 64,
            "active_model_before_sha256": "d" * 64,
            "active_model_after_sha256": "d" * 64,
        },
    }
    return {"evaluation_id": "unit-scoring-only", "participants": people, "stewards": [steward]}


def test_observed_scoring_uses_the_same_ten_and_actual_timing_thresholds(acceptance):
    value = scoring_fixture()
    result = acceptance.usability(value)
    assert result["create_and_link"] == result["find_and_open"] == 9
    assert result["newcomers"] == result["ease_at_least_four"] == 8
    changes = [
        ("researcher_create_and_link", "facilitator_assistance", True),
        ("researcher_find_and_open", "correct_dataset_visibly_open", False),
    ]
    for section, field, changed in changes:
        failed = deepcopy(value)
        failed["participants"][0][section][field] = changed
        with pytest.raises(ValueError, match="targets"):
            acceptance.usability(failed)
    failed = deepcopy(value)
    failed["participants"][0]["researcher_create_and_link"]["elapsed_seconds"] = 1
    with pytest.raises(ValueError, match="timing"):
        acceptance.usability(failed)


def test_missing_client_evidence_still_lists_every_operation_surface(acceptance):
    root = Path(__file__).parents[1]
    rows = acceptance.unmeasured_operations(root, acceptance.registry(root), "unrun")
    assert len(rows) == 384 and all(row["state"] == "unrun" for row in rows)
    assert len({(row["operation"], row["client"]) for row in rows}) == 384


def test_passed_label_without_the_foundation_observations_is_rejected(acceptance, tmp_path):
    observed = tmp_path / "observed.json"
    observed.write_text('{"state":"passed"}')
    report = tmp_path / "foundation.json"
    report.write_text(
        json.dumps(
            {
                "state": "passed",
                "task": "T032",
                "evidence": {observed.name: acceptance.digest(observed)},
            }
        )
    )
    result = acceptance.gate(tmp_path, {"path": report.name, "validator": "foundation"})
    assert result["state"] == "failed"


@pytest.mark.parametrize("limit", [60, 300])
def test_rounded_display_time_cannot_hide_a_late_usability_task(acceptance, limit):
    checks = importlib.import_module("acceptance_checks")
    observed = {
        "started_monotonic_ns": 10,
        "finished_monotonic_ns": 10 + limit * 1_000_000_000,
        "elapsed_seconds": limit,
    }
    assert checks.timed(observed) == limit
    observed["finished_monotonic_ns"] += 1
    assert checks.timed(observed) > limit
    observed["finished_monotonic_ns"] += 60_000_000
    with pytest.raises(ValueError, match="timing differs"):
        checks.timed(observed)
