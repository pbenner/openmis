"""The story collector refuses absent, failed or changed native evidence."""

import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def collector(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("files_acceptance")
    progress = tmp_path / "progress.json"
    inventory = {
        "format": "openmis.task-validation-progress/1",
        "task": "T109",
        "passed_cases": [],
        "checks": [],
    }
    for name in sorted(module.REQUIRED):
        path = tmp_path / (name + ".json")
        report = {
            "format": "openmis.files-evidence/1",
            "fixture_only": True,
            "state": "passed",
            "case": name,
            "run_id": "reporting-unit-test",
            "executable_sha256": "unit-executable",
            "source_files": {"fixture.py": "unit-source"},
            "before": {"schema": {"unit": "same"}},
            "after": {"schema": {"unit": "same"}},
            "transitions": [{"unit": True}],
            "started_at": "unit-start",
            "finished_at": "unit-end",
        }
        if name.startswith("ui-"):
            report["client"] = {
                "kind": "browser",
                "fabricated_api_replies": False,
                "page_errors": [],
                "unexpected_external_requests": [],
            }
        path.write_text(json.dumps(report))
        inventory["passed_cases"].append(
            {
                "case": name,
                "run_id": report["run_id"],
                "report": path.name,
                "sha256": module.digest(path),
                "executable_sha256": report["executable_sha256"],
                "source_files": report["source_files"],
            }
        )
    progress.write_text(json.dumps(inventory))
    return module, tmp_path, progress, inventory


def test_missing_case_cannot_produce_a_story_pass(collector):
    module, root, progress, inventory = collector
    absent = inventory["passed_cases"].pop()["case"]
    progress.write_text(json.dumps(inventory))
    with pytest.raises(ValueError, match=absent):
        module.collect(root, progress)


@pytest.mark.parametrize("fault", ["changed", "failed", "schema", "browser"])
def test_invalid_case_cannot_produce_a_story_pass(collector, fault):
    module, root, progress, inventory = collector
    entry = next(item for item in inventory["passed_cases"] if item["case"].startswith("ui-"))
    path = root / entry["report"]
    report = json.loads(path.read_text())
    if fault == "failed":
        report["state"] = "failed"
    elif fault == "schema":
        report["after"]["schema"] = {"unit": "changed"}
    elif fault == "browser":
        report["client"]["fabricated_api_replies"] = True
    else:
        report["source_files"]["fixture.py"] = "changed-after-selection"
    path.write_text(json.dumps(report))
    if fault != "changed":
        entry["sha256"] = module.digest(path)
        progress.write_text(json.dumps(inventory))
    with pytest.raises(ValueError):
        module.collect(root, progress)


def test_complete_inventory_preserves_builds_without_claiming_final_certification(collector):
    module, root, progress, _inventory = collector
    result = module.collect(root, progress)
    assert result["state"] == "passed" and result["case_count"] == len(module.REQUIRED)
    assert result["compatibility_certified"] is False and result["fixture_only"] is True
    assert {case["case"] for case in result["cases"]} == module.REQUIRED
