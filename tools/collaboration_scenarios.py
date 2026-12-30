"""Measured public native scenarios; unsupported and failed cases cannot pass."""

import argparse
import fcntl
import json
import os
import re
import uuid
from datetime import UTC, datetime
from pathlib import Path

from collaboration_cases import CASES
from collaboration_fixture import CollaborationFixture
from collaboration_preservation import compare
from collaboration_replicas import ReplicaFixture
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_data import prepare
from files_http import FileClient
from forms_preservation import snapshot
from native_fixture import digest, write_json


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.collaboration-scenarios/1"
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("Explicit isolated public collaboration bindings required")
    case = os.environ.get("OPENMIS_SCENARIO_CASE")
    if args.recovery is not None:
        case = "recovery-" + args.recovery
    if case not in CASES or args.browser != case.startswith("ui-"):
        raise ValueError("Select an implemented collaboration case; no acceptance claimed")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "collaboration-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid collaboration run identity")
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("Absolute non-symlink evidence root required")
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    root = evidence / run_id
    root.mkdir(mode=0o700)
    output = args.report or Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not output.is_absolute() or output.exists():
        raise ValueError("Fresh absolute collaboration report required")
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fixture_type = ReplicaFixture if case == "recovery-four-replicas" else CollaborationFixture
        fixture = fixture_type(settings, root)
        profile, patch = load(Path(settings["profile"])), load(Path(settings["patch_manifest"]))
        report = {
            "format": "openmis.collaboration-evidence/1",
            "fixture_only": True,
            "compatibility_certified": False,
            "case": case,
            "run_id": run_id,
            "state": "running",
            "started_at": datetime.now(UTC).isoformat(),
            "reference": verify_installed_reference(fixture.reference, profile, patch),
            "executable_sha256": digest(fixture.executable),
            "adapter_revision": profile["adapter_revision"],
            "source_files": {
                p.name: digest(p)
                for p in sorted(Path(__file__).parent.glob("*.py"))
                if p.name.startswith(
                    (
                        "collaboration_",
                        "files_",
                        "forms_",
                        "governance_",
                        "compatibility_",
                        "fixture_transport",
                        "native_",
                    )
                )
            },
            "ui_files": {
                p.name: digest(p) for p in sorted(Path(settings["ui"]).iterdir()) if p.is_file()
            },
        }
        write_json(root / "progress.json", report)
        failure = None
        try:
            fixture.enter()
            client = FileClient(fixture.ready)
            data = prepare(fixture, client)
            before = snapshot(fixture)
            write_json(root / "preservation-before.json", before)
            report.update(CASES[case](fixture, client, data))
            after = snapshot(fixture)
            write_json(root / "preservation-after.json", after)
            report["native_preservation"], report["preservation"] = compare(before, after)
            report["before"] = {"schema": before["summary"]["schema"]}
            report["after"] = {"schema": after["summary"]["schema"]}
            report["unresolved_participants"] = fixture.reference.rows(
                "postgres", "SELECT gid,database FROM pg_prepared_xacts ORDER BY gid"
            )
            assert not report["unresolved_participants"]
            write_json(root / "before-handover.json", report)
        except BaseException as error:
            failure = error
            report["failure_type"] = type(error).__name__
        finally:
            if "client" in locals():
                write_json(root / "http-observations.json", client.observations)
            try:
                fixture.leave()
            except BaseException as error:
                report["handover_failure_type"] = type(error).__name__
                if failure is None:
                    failure = error
            if failure is not None:
                report.update(
                    state="failed",
                    finished_at=datetime.now(UTC).isoformat(),
                    retained_writer_epoch=fixture.writer["epoch"] if fixture.writer else None,
                )
                write_json(root / "failure.json", report)
                write_json(root / "progress.json", report)
        if failure is not None:
            raise failure
        report["native_after"] = verify_installed_reference(fixture.reference, profile, patch)
        report["transitions"] = fixture.cycles.transitions
        report.update(state="passed", finished_at=datetime.now(UTC).isoformat())
        if len(json.dumps(report).encode()) > 16_777_216:
            raise ValueError("Collaboration report exceeds acceptance budget")
        write_json(root / "case.json", report)
        if output != root / "case.json":
            write_json(output, report)
        print("Measured collaboration evidence:", output)
        return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--recovery")
    parser.add_argument("--report", type=Path)
    parser.add_argument("--browser", action="store_true")
    args = parser.parse_args()
    if args.recovery == "all" or (args.recovery and "," in args.recovery):
        from collaboration_matrix import run as matrix

        matrix(args, CASES, run)
    else:
        run(args)


if __name__ == "__main__":
    main()
