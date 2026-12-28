"""Qualification refuses incomplete, stale or mixed native acceptance evidence."""

import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def evidence(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("compatibility_qualification")
    profile = {"adapter_revision": "a" * 64, "artifacts": {"bundle_sha256": "b" * 64}}
    patch = {"patched_server_sha256": "c" * 64}
    profile_path, patch_path = tmp_path / "profile.json", tmp_path / "patch.json"
    profile_path.write_text(json.dumps(profile))
    patch_path.write_text(json.dumps(patch))
    paths = []
    for name, count in module.REQUIRED.items():
        for i in range(count):
            root = tmp_path / (name + str(i))
            root.mkdir()
            path = root / "case.json"
            source = root / "case.sources"
            source.mkdir()
            (source / "profile.json").write_bytes(profile_path.read_bytes())
            (source / "patch.json").write_bytes(patch_path.read_bytes())
            path.write_text(
                json.dumps(
                    {
                        "format": "openmis.native-compatibility-evidence/1",
                        "case": name,
                        "case_passed": True,
                        "fixture_only": True,
                        "compatibility_certified": False,
                        "adapter_revision": profile["adapter_revision"],
                        "release_bundle_sha256": profile["artifacts"]["bundle_sha256"],
                        "before": {"schema": {"native": "d" * 64}},
                        "after": {"schema": {"native": "d" * 64}},
                        "reference": {"server_sha256": patch["patched_server_sha256"]},
                        "worker_sha256": "e" * 64,
                        "owner_after": "legacy" if i == 0 else "openmis",
                    }
                )
            )
            paths.append(path)
    log = (
        "\n".join("Native compatibility evidence: " + str(p) for p in paths)
        + "\ntest result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1s\n"
    )
    return module, log, profile, patch, profile_path, patch_path, paths


def test_complete_scoped_evidence_is_accepted(evidence):
    module, log, profile, patch, profile_path, patch_path, paths = evidence
    assert len(module.validate(log, profile, patch, profile_path, patch_path)) == len(paths) == 30


@pytest.mark.parametrize(
    "fault",
    [
        "partial",
        "duplicate",
        "failed-case",
        "different-worker",
        "stale-adapter",
        "changed-schema",
        "wrong-library",
        "changed-profile",
        "single-direction",
    ],
)
def test_unqualified_evidence_is_rejected(evidence, fault):
    module, log, profile, patch, profile_path, patch_path, paths = evidence
    path = paths[0]
    case = json.loads(path.read_text())
    if fault == "partial":
        log = log.replace("9 passed", "8 passed")
    elif fault == "duplicate":
        log = log.replace(str(paths[1]), str(path))
    elif fault == "changed-profile":
        (path.with_suffix(".sources") / "profile.json").write_text("{}")
    elif fault == "single-direction":
        path = next(p for p in paths if p.parent.name == "handover-writer-exclusion1")
        case = json.loads(path.read_text())
        case["owner_after"] = "legacy"
    elif fault == "failed-case":
        case["case_passed"] = False
    elif fault == "different-worker":
        case["worker_sha256"] = "f" * 64
    elif fault == "stale-adapter":
        case["adapter_revision"] = "f" * 64
    elif fault == "changed-schema":
        case["after"]["schema"]["native"] = "f" * 64
    else:
        case["reference"]["server_sha256"] = "f" * 64
    path.write_text(json.dumps(case))
    with pytest.raises(ValueError):
        module.validate(log, profile, patch, profile_path, patch_path)
