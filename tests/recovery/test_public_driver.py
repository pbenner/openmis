"""Evidence must reject lost baseline data and retain interrupted matrix results."""

import importlib
import json
from argparse import Namespace
from copy import deepcopy
from pathlib import Path

import pytest


@pytest.fixture
def compare(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[2] / "tools"))
    return importlib.import_module("collaboration_preservation").compare


@pytest.fixture
def matrix(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[2] / "tools"))
    return importlib.import_module("collaboration_matrix").run


def baseline():
    return {
        "summary": {
            "schema": {"main": "unchanged-schema"},
            "files": {"original.bin": {"size": 1, "sha256": "original"}},
            "service_configuration": {"native": "unchanged"},
            "native_definitions": {"type": "original"},
        },
        "rows": {
            "openbis_prod": {
                "samples_all": [{"digest": "old-record", "copies": 1, "owner": None}],
                "sample_properties_history": [{"digest": "old-history", "copies": 1, "owner": "1"}],
            }
        },
        "record_ids": {"samples_all": ["1"]},
    }


def test_new_scenario_content_does_not_hide_changes_to_baseline_content(compare):
    before = baseline()
    after = deepcopy(before)
    after["summary"]["files"]["new.bin"] = {"size": 2, "sha256": "new"}
    after["record_ids"]["samples_all"].append("2")
    after["rows"]["openbis_prod"]["samples_all"].append(
        {"digest": "new-record", "copies": 1, "owner": None}
    )
    after["rows"]["openbis_prod"]["sample_properties_history"].append(
        {"digest": "new-history", "copies": 1, "owner": "2"}
    )
    checked, evidence = compare(before, after)
    assert checked["new_committed_files"] == ["new.bin"]
    assert evidence["committed_files"]["after"] == before["summary"]["files"]
    after["summary"]["files"]["original.bin"]["sha256"] = "changed"
    with pytest.raises(AssertionError):
        compare(before, after)


@pytest.mark.parametrize("table", ["samples_all", "sample_properties_history"])
def test_a_changed_existing_native_row_cannot_pass_preservation(table, compare):
    before = baseline()
    after = deepcopy(before)
    after["rows"]["openbis_prod"][table][0]["digest"] = "changed"
    with pytest.raises(AssertionError):
        compare(before, after)


def test_failed_native_case_stops_matrix_and_retains_completed_evidence(
    tmp_path, monkeypatch, matrix
):
    monkeypatch.setenv("OPENMIS_SCENARIO_RUN_ID", "measured")
    calls = []

    def execute(args):
        calls.append(args.recovery)
        if args.recovery == "second":
            raise RuntimeError("actual executor failed")
        value = {"state": "passed", "run_id": "measured-00"}
        args.report.write_text(json.dumps(value))
        return value

    report = tmp_path / "matrix.json"
    args = Namespace(
        recovery="first,second,third", report=report, settings=tmp_path / "private.json"
    )
    with pytest.raises(RuntimeError, match="actual executor failed"):
        matrix(args, {"recovery-" + k: None for k in ("first", "second", "third")}, execute)
    value = json.loads(report.read_text())
    assert value["state"] == "failed" and calls == ["first", "second"]
    assert [case["case"] for case in value["cases"]] == ["first"]
    assert value["compatibility_certified"] is False


def test_unknown_matrix_case_is_rejected_before_native_execution(tmp_path, matrix):
    args = Namespace(recovery="known,unknown", report=tmp_path / "matrix.json")
    with pytest.raises(ValueError, match="unsupported"):
        matrix(args, {"recovery-known": None}, lambda _: pytest.fail("must not execute"))
