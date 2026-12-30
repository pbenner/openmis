"""Aggregation compares builds across deliberate native process restarts."""

import importlib
import json
from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def reports(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("forms_acceptance")
    source = Path(module.__file__).parent
    reference = {
        "patch_id": "unit-test-patch",
        "libraries": {
            "as": {
                "relative_path": "installed/test.jar",
                "sha256": "a" * 64,
                "image": "b" * 64,
            }
        },
    }
    paths = []
    for i, case in enumerate(module.CASES):
        before, after = deepcopy(reference), deepcopy(reference)
        before["libraries"]["as"].update(worker_id=f"before-{i}", worker_started_at=str(i))
        after["libraries"]["as"].update(worker_id=f"after-{i}", worker_started_at=str(i + 1))
        report = {
            "format": "openmis.forms-evidence/1",
            "case": case,
            "run_id": f"unit-test-{i}",
            "state": "passed",
            "fixture_only": True,
            "executable_sha256": "c" * 64,
            "source_files": {
                "forms_scenarios.py": module.digest(source / "forms_scenarios.py"),
                "forms_acceptance.py": "old-assembler-snapshot",
            },
            "ui_files": {"ui.wasm": "d" * 64},
            "inputs": {"profile": {"sha256": "e" * 64}},
            "reference": before,
            "native_after": after,
            "native_preservation": dict.fromkeys(
                (
                    "unrelated_records_unchanged",
                    "unrelated_history_unchanged",
                    "committed_files_unchanged",
                ),
                True,
            ),
            "before": {"schema": {"test": "f" * 64}},
            "after": {"schema": {"test": "f" * 64}},
        }
        path = tmp_path / f"case-{i}.json"
        path.write_text(json.dumps(report))
        paths.append(path)
    return module, SimpleNamespace(reports=paths, output=tmp_path / "assembled.json")


def test_restarts_keep_build_identity_and_original_runtime_evidence(reports):
    module, args = reports
    originals = [p.read_bytes() for p in args.reports]
    module.run(args)
    result = json.loads(args.output.read_text())
    assert result["reference"]["libraries"]["as"]["sha256"] == "a" * 64
    assert "worker_id" not in result["reference"]["libraries"]["as"]
    assert result["assembler_sha256"] == module.digest(Path(module.__file__))
    assert "forms_acceptance.py" not in result["source_files"]
    assert [p.read_bytes() for p in args.reports] == originals
    assert all(c["sha256"] == module.digest(Path(c["report"])) for c in result["cases"])


@pytest.mark.parametrize("phase", ["reference", "native_after"])
@pytest.mark.parametrize("field", ["sha256", "image", "relative_path"])
def test_changed_native_build_or_binding_is_rejected(reports, phase, field):
    module, args = reports
    report = json.loads(args.reports[1].read_text())
    report[phase]["libraries"]["as"][field] = "different"
    args.reports[1].write_text(json.dumps(report))
    with pytest.raises(ValueError, match="Native build changed"):
        module.run(args)
    assert not args.output.exists()


def test_runner_changes_after_measurement_still_reject_acceptance(reports):
    module, args = reports
    for path in args.reports:
        report = json.loads(path.read_text())
        report["source_files"]["forms_scenarios.py"] = "0" * 64
        path.write_text(json.dumps(report))
    with pytest.raises(ValueError, match="Scenario implementation changed"):
        module.run(args)
    assert not args.output.exists()
