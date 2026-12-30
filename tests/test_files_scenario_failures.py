"""Failed scenario evidence must remain failed when physical handover also fails."""

import importlib
import json
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.mark.parametrize(
    "scenario_fails,handover_fails", [(True, True), (True, False), (False, True)]
)
def test_failure_retains_first_error_and_never_emits_a_passing_report(
    tmp_path, monkeypatch, scenario_fails, handover_fails
):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("files_scenarios")
    executable = tmp_path / "unit-fixture-executable"
    executable.write_text("Not a native executable; reporting test only.")
    profile, patch = tmp_path / "profile.json", tmp_path / "patch.json"
    profile.write_text(json.dumps({"adapter_revision": "unit-fixture"}))
    patch.write_text("{}")
    settings = tmp_path / "settings.json"
    settings.write_text(
        json.dumps(
            {
                "format": "openmis.files-scenarios/1",
                "fixture_only": True,
                "evidence_root": str(tmp_path / "evidence"),
                "profile": str(profile),
                "patch_manifest": str(patch),
            }
        )
    )

    class Fixture:
        def __init__(self, _settings, root):
            self.root = root
            self.executable = executable
            self.reference = object()
            self.cycles = SimpleNamespace(transitions=[])
            self.writer = None
            self.ready = None
            self.preservation_budget = 1_048_576

        def preserve(self):
            return {"schema": {"reporting-fixture": "unchanged"}}

        def enter(self):
            self.writer = {"epoch": 11}

        def leave(self):
            if handover_fails:
                raise ValueError("retained unresolved operation")
            self.writer = None

    def scenario(_fixture, _client, _size):
        if scenario_fails:
            raise RuntimeError("original scenario failure")
        return {}

    monkeypatch.setattr(module, "FilesFixture", Fixture)
    monkeypatch.setattr(module, "FileClient", lambda _ready: SimpleNamespace(observations=[]))
    monkeypatch.setattr(module, "verify_installed_reference", lambda *_args: {"unit_fixture": True})
    monkeypatch.setitem(module.CASES, "transfer-chunks", scenario)
    monkeypatch.setenv("OPENMIS_SCENARIO_CASE", "transfer-chunks")
    monkeypatch.setenv("OPENMIS_SCENARIO_RUN_ID", "reporting-fixture")
    monkeypatch.setenv("OPENMIS_SCENARIO_REPORT", str(tmp_path / "external-report.json"))
    with pytest.raises(RuntimeError if scenario_fails else ValueError):
        module.run(SimpleNamespace(settings=settings, browser=False, size_bytes=1))
    root = tmp_path / "evidence/reporting-fixture"
    failed = json.loads((root / "failure.json").read_text())
    assert failed["state"] == "failed" and failed["compatibility_certified"] is False
    assert failed["preservation_max_total_file_bytes"] == 1_048_576
    assert json.loads((root / "progress.json").read_text()) == failed
    assert failed["retained_writer_epoch"] == (11 if handover_fails else None)
    if scenario_fails:
        assert failed["failure_type"] == "RuntimeError"
    if handover_fails:
        assert failed["handover_failure_type"] == "ValueError"
    assert not (root / "case.json").exists()
    assert not (tmp_path / "external-report.json").exists()
