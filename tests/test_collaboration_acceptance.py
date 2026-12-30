"""Missing native cases, publication safety or authentic UI evidence cannot pass US5."""

import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def collector(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("collaboration_acceptance")
    inventory = {
        "format": "openmis.task-validation-progress/1",
        "task": "T116",
        "passed_cases": [],
        "checks": [],
    }
    for name in sorted(module.REQUIRED):
        path = tmp_path / (name + ".json")
        report = {
            "format": "openmis.collaboration-evidence/1",
            "state": "passed",
            "fixture_only": True,
            "compatibility_certified": False,
            "case": name,
            "run_id": "collector-unit-test",
            "executable_sha256": "unit-build",
            "source_files": {"fixture.py": "unit-source"},
            "ui_files": {"app.wasm": "unit-ui"},
            "adapter_revision": "unit-adapter",
            "before": {"schema": {"unit": "same"}},
            "after": {"schema": {"unit": "same"}},
            "transitions": [{"unit": True}],
            "unresolved_participants": [],
            "started_at": "unit-start",
            "finished_at": "unit-end",
            "preservation": {
                k: {"before": {"unit": "same"}, "after": {"unit": "same"}}
                for k in ("unrelated_records", "unrelated_history", "committed_files")
            },
        }
        if name.startswith("ui-"):
            report["client"] = {
                "kind": "browser",
                "implementation": "shared-wasm-ui",
                "version": "unit",
                "actions": ["unit"],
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
    log = tmp_path / "check.log"
    log.write_text("Collector unit test, not native acceptance\n")
    inventory["checks"].append({"log": log.name, "sha256": module.digest(log), "exit_code": 0})
    progress = tmp_path / "inventory.json"
    progress.write_text(json.dumps(inventory))
    return module, tmp_path, progress, inventory


def test_missing_case_is_identified(collector):
    module, root, progress, inventory = collector
    absent = inventory["passed_cases"].pop()["case"]
    progress.write_text(json.dumps(inventory))
    with pytest.raises(ValueError, match=absent):
        module.collect(root, progress)


@pytest.mark.parametrize(
    "fault", ["changed", "failed", "schema", "browser", "history", "unresolved"]
)
def test_invalid_observation_cannot_produce_a_story_pass(collector, fault):
    module, root, progress, inventory = collector
    entry = next(e for e in inventory["passed_cases"] if e["case"].startswith("ui-"))
    path = root / entry["report"]
    report = json.loads(path.read_text())
    if fault == "failed":
        report["state"] = "failed"
    elif fault == "schema":
        report["after"]["schema"] = {"unit": "changed"}
    elif fault == "browser":
        report["client"]["fabricated_api_replies"] = True
    elif fault == "history":
        report["preservation"]["unrelated_history"]["after"] = {"unit": "missing"}
    elif fault == "unresolved":
        report["unresolved_participants"] = ["native-transaction"]
    else:
        report["source_files"] = {"fixture.py": "unmeasured-source"}
    path.write_text(json.dumps(report))
    if fault != "changed":
        entry["sha256"] = module.digest(path)
        progress.write_text(json.dumps(inventory))
    with pytest.raises(ValueError):
        module.collect(root, progress)


def test_failed_validation_log_cannot_pass(collector):
    module, root, progress, inventory = collector
    inventory["checks"][0]["exit_code"] = 1
    progress.write_text(json.dumps(inventory))
    with pytest.raises(ValueError, match="validation command failed"):
        module.collect(root, progress)


def test_complete_inventory_preserves_scope_and_versions(collector):
    module, root, progress, _ = collector
    result = module.collect(root, progress)
    assert result["state"] == "passed" and result["case_count"] == 34
    assert result["compatibility_certified"] is False and result["fixture_only"] is True
    assert {c["case"] for c in result["cases"]} == module.REQUIRED
