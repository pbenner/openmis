"""Real browser/native guided form acceptance; incomplete cases cannot report success."""

import argparse
import fcntl
import json
import os
import re
import uuid
from datetime import UTC, datetime
from pathlib import Path

from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from forms_accessibility import run as accessibility
from forms_create import run as create
from forms_fixture import prepare
from forms_preservation import compare, snapshot
from forms_readback import read
from forms_recovery import run as recovery
from governance_fixture import GovernanceFixture
from governance_http import Client
from native_fixture import digest, write_json

CASES = {
    "guided-create-edit-link": create,
    "guided-recoverable-save": recovery,
    "guided-accessibility-and-states": accessibility,
}


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.forms-scenarios/1"
        or settings.get("fixture_only") is not True
        or settings.get("record_operations") is not True
    ):
        raise ValueError("Explicit native form fixture settings required")
    case = os.environ.get("OPENMIS_SCENARIO_CASE")
    if case not in CASES:
        raise ValueError("Select an implemented form scenario; no acceptance claimed")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "forms-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid form run identity")
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("Absolute non-symlink evidence root required")
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    root = evidence / run_id
    root.mkdir(mode=0o700)
    report_path = Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not report_path.is_absolute() or report_path.exists():
        raise ValueError("Fresh absolute report path required")
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fixture = GovernanceFixture(settings, root)
        reference = verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        )
        report = {
            "format": "openmis.forms-evidence/1",
            "fixture_only": True,
            "case": case,
            "run_id": run_id,
            "reference": reference,
            "state": "running",
            "compatibility_certified": False,
            "source_review_scope": "Original synthetic supplied release; no real maintainer approval",
            "started_at": datetime.now(UTC).isoformat(),
            "executable_sha256": digest(fixture.executable),
            "source_files": {
                p.name: digest(p)
                for p in sorted(Path(__file__).parent.glob("*.py"))
                if p.name.startswith(("forms_", "governance_", "compatibility_", "native_fixture"))
            },
            "ui_files": {
                p.name: digest(p) for p in sorted(Path(settings["ui"]).iterdir()) if p.is_file()
            },
            "inputs": {
                k: {"path": settings[k], "sha256": digest(Path(settings[k]))}
                for k in (
                    "native_bindings",
                    "profile",
                    "inspection",
                    "catalog_queries",
                    "patch_manifest",
                )
            },
        }
        write_json(root / "progress.json", report)
        try:
            fixture.enter()
            client = Client(fixture.ready)
            data = prepare(fixture, client)
            write_json(root / "process.json", data)
            before = snapshot(fixture)
            write_json(root / "preservation-before.json", before)
            result = CASES[case](fixture, client, data)
            after = snapshot(fixture)
            write_json(root / "preservation-after.json", after)
            report.update(result)
            report["server_validation"] = data["server_validation"]
            report.update(
                native_preservation=compare(before, after),
                before=before["summary"],
                after=after["summary"],
                process=dict(data["process"], approval_basis="upstream_release"),
            )
        finally:
            if "client" in locals():
                write_json(root / "http-observations.json", client.observations)
            fixture.leave()
        report["native_after"] = verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        )
        native = read(fixture.reference, report.pop("native_ids"))
        write_json(root / "java-readback.json", native)
        for identity, expected in report["expected_native"].items():
            assert {k: native[identity][k] for k in expected} == expected
        for action in report.get("actions", {}).values():
            action["native_readback"] = {
                k: native[action["record_id"]][k] for k in action["expected"]
            }
            assert action["expected"] == action["native_readback"]
        if "parent_child" in report:
            edge = report["parent_child"]
            assert edge["target"] in native[edge["source"]]["children"]
            assert edge["source"] in native[edge["target"]]["parents"]
        report.update(
            state="passed",
            completed_at=datetime.now(UTC).isoformat(),
            transitions=fixture.cycles.transitions,
        )
        if len(json.dumps(report).encode()) > 16_777_216:
            raise ValueError("Form report exceeds acceptance budget")
        write_json(report_path, report)
        if report_path != root / "case.json":
            write_json(root / "case.json", report)
        write_json(
            root / "progress.json",
            {"state": "passed", "report": str(report_path), "sha256": digest(report_path)},
        )
        print("Measured form case passed:", case, "evidence:", report_path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
