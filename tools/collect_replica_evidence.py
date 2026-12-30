"""Collect actual four-API process-loss evidence without claiming production deployment."""

import argparse
import re
from collections import Counter
from pathlib import Path

from compatibility_scenarios import load
from native_fixture import digest, write_json


def collect(args):
    if args.output.exists():
        raise ValueError("Select a fresh replica acceptance report")
    report = load(args.native)
    assert report["format"] == "openmis.collaboration-evidence/1"
    assert report["case"] == "recovery-four-replicas" and report["state"] == "passed"
    assert report["fixture_only"] is True and report["compatibility_certified"] is False
    assert report["reference"]["patch_id"] == "openbis-7.0.0-openmis-null-array-history-1"
    assert report["before"]["schema"] == report["after"]["schema"]
    assert set(report["before"]["schema"]) == {"openbis_prod", "messages_prod", "pathinfo_prod"}
    assert report["unresolved_participants"] == []
    assert len(report["replicas"]) == 4
    for field in ("pid", "endpoint"):
        assert len({r[field] for r in report["replicas"]}) == 4
    acknowledged = report["acknowledgements"]
    assert len(acknowledged) == report["acknowledged_effects"] == 8
    assert Counter(r["api"] for r in acknowledged) == {0: 2, 1: 2, 2: 2, 3: 2}
    assert all(r["status"] == 202 for r in acknowledged)
    assert report["api_loss"]["returncode"] == -9
    assert report["surviving_api_count"] == 3
    live = report["live_owner"]
    assert live["alive_after_lease_expiry"] is True and live["prepared_before_fence"]
    assert live["unfenced_recovery"]["unfenced_reclaim_rejected"] is True
    assert live["unfenced_recovery"]["unfenced_recovery_claim_rejected"] is True
    assert live["job_before_unfenced_claim"] == live["job_after_unfenced_claim"]
    recovery = report["recovery"]
    assert recovery["business_resubmissions"] == 0 and recovery["pending_operations"] == []
    assert recovery["replay"]["native_before"] == recovery["replay"]["native_after"]
    assert any(t.get("recovery_epoch") == recovery["recovery_epoch"] for t in report["transitions"])
    assert report["lost_acknowledged_effects"] == report["duplicate_effects"] == 0
    assert len(report["settled"]) == len(report["native_readback"]) == 8
    for settled in report["settled"]:
        assert settled["native_effect_count"] == 1 and len(settled["jobs"]) == 1
        assert settled["jobs"][0]["id"] == settled["operation_id"]
        assert settled["changed_intent_status"] == 409
        wanted = settled["record"]
        actual = report["native_readback"][wanted["id"]]
        assert {k: actual[k] for k in wanted} == wanted
    assert len(report["cross_instance_replays"]) == 23
    profiles = load(args.compose)
    assert profiles["state"] == "passed"
    assert profiles["compose_sha256"] == digest(args.root / "dev/compose.yml")
    assert profiles["profiles"]["openmis-readonly-four"]["api_replicas"] == 4
    assert profiles["missing_required_image_rejected"] is True
    assert profiles["deployment_started"] is False
    entrypoint = load(args.entrypoint)
    assert entrypoint["state"] == "passed"
    assert entrypoint["entrypoint_sha256"] == digest(args.root / "dev/openmis-container.sh")
    test = args.native_test.read_text()
    assert (
        "test four_instances_preserve_acknowledged_effects_after_api_and_worker_loss ... ok" in test
    )
    assert "test result: ok. 1 passed; 0 failed" in test
    check = args.required_check.read_text()
    assert "make: ***" not in check and "test result: FAILED" not in check
    assert "Architecture checks passed" in check and "Success: no issues found" in check
    assert "Doc-tests openmis_desktop" in check
    python = re.findall(r"(\d+) passed, (\d+) deselected", check)
    assert len(python) == 1
    paths = (args.native, args.compose, args.entrypoint, args.native_test, args.required_check)
    result = {
        "task": "T140",
        "state": "passed",
        "fixture_only": True,
        "compatibility_certified": False,
        "api_instances": 4,
        "acknowledged_effects": 8,
        "cross_instance_replays": 23,
        "lost_acknowledged_effects": 0,
        "duplicate_effects": 0,
        "required_check": {
            "rust_passed": sum(map(int, re.findall(r"test result: ok\. (\d+) passed", check))),
            "python_passed": int(python[0][0]),
            "python_external_deselected": int(python[0][1]),
        },
        "evidence": {str(p): digest(p) for p in paths},
        "limitations": [
            *report["limitations"],
            *entrypoint["limitations"],
            "Compose profiles expose current read-only server/projection behavior; the production mutation dispatcher remains idle.",
            "The official Compose parser validated configuration; no Compose deployment was started.",
        ],
    }
    write_json(args.output, result)
    print("Measured replica acceptance:", args.output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    for name in ("native", "compose", "entrypoint", "native-test", "required-check", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    for key in vars(args):
        setattr(args, key, getattr(args, key).absolute())
    collect(args)
