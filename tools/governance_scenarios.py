"""Public governance scenarios with fresh measured evidence and native fencing."""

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
from governance_activation import run as activation
from governance_cases import (
    authority,
    bypass,
    catalog,
    composition,
    preservation,
    revisions,
    supplied,
)
from governance_fixture import GovernanceFixture
from governance_http import Client
from governance_native import independent
from native_fixture import digest, write_json

CASES = {
    "supplied-schema-catalog": {"supplied-schema-catalog": supplied},
    "process-composition": {"catalog-and-process-revisions": composition},
    "second-schema-provider": {"independent-provider": independent},
    "approved-schema-update-and-conflicts": {"native-metadata-activation": activation},
    "schema-proposal-review": {"authority-policy": authority},
    "schema-review-bypass-and-revision-change": {
        "approval-bypass": bypass,
        "candidate-and-resource-revisions": revisions,
    },
}


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.governance-scenarios/1"
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("Explicit governance fixture scenario settings required")
    cases = CASES.get(args.scenario, {})
    if args.scenario == "browser-processes":
        from governance_browser import composition as browser_composition
        from governance_browser import proposal as browser_proposal

        cases = {
            "steward-catalog-and-composition": browser_composition,
            "steward-proposal-and-review": browser_proposal,
        }
    case = os.environ.get("OPENMIS_SCENARIO_CASE")
    if case is None and len(cases) == 1:
        case = next(iter(cases))
    if case not in cases:
        raise ValueError("Select an implemented governance scenario case; no acceptance claimed")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "governance-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid governance run identity")
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("Absolute non-symlink evidence root required")
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    root = evidence / run_id
    root.mkdir(mode=0o700)
    report_path = Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not report_path.is_absolute() or report_path.exists():
        raise ValueError("Fresh absolute report path required")
    # One physical fixture can have only one writer generation. Parallel callers
    # fail clearly; the registered integration suite runs with --test-threads=1.
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fixture = GovernanceFixture(settings, root)
        reference = verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        )
        report = {
            "format": "openmis.governance-evidence/1",
            "fixture_only": True,
            "scenario": args.scenario,
            "case": case,
            "run_id": run_id,
            "state": "running",
            "review_provider": "controlled-source-review-fixture",
            "reference": reference,
            "compatibility_certified": False,
            "source_review_scope": "Synthetic source decisions; no real maintainer approval or external submissions",
            "executor_sha256": digest(Path(__file__)),
            "executable_sha256": digest(fixture.executable),
            "source_files": {
                p.name: digest(p)
                for p in sorted(Path(__file__).parent.glob("*.py"))
                if p.name.startswith(("governance_", "compatibility_", "native_fixture"))
            },
            "started_at": datetime.now(UTC).isoformat(),
            "inputs": {
                key: {"path": settings[key], "sha256": digest(Path(settings[key]))}
                for key in (
                    "native_bindings",
                    "profile",
                    "inspection",
                    "catalog_queries",
                    "patch_manifest",
                )
            },
            "ui_files": {
                p.name: digest(p) for p in sorted(Path(settings["ui"]).iterdir()) if p.is_file()
            },
        }
        write_json(root / "progress.json", report)
        if case == "native-metadata-activation":
            from governance_seed import prepare

            prepare(fixture)
        try:
            fixture.enter()
            client = Client(fixture.ready)
            before = preservation(fixture)
            entries, releases = catalog(client)
            if args.bundle is not None:
                if (
                    not args.bundle.is_absolute()
                    or args.bundle.is_symlink()
                    or digest(args.bundle)
                    != releases["org.bamresearch.bam-masterdata"]["content_digest"]
                ):
                    raise ValueError(
                        "The selected supplied bundle does not match the catalog artifact"
                    )
            result = cases[case](fixture, client, entries, releases)
            before.update(result.pop("before", {}))
            after = preservation(fixture)
            after.update(result.pop("after", {}))
            report.update(result)
            assert before["schema"] == after["schema"]
            assert before["research_records"] == after["research_records"]
            assert before["native_history"] == after["native_history"]
            assert before["files"] == after["files"]
            assert before["service_configuration"] == after["service_configuration"]
            report.update(before=before, after=after, http_observations=client.observations)
        finally:
            if "client" in locals():
                write_json(root / "http-observations.json", client.observations)
            fixture.leave()
        report["transitions"] = fixture.cycles.transitions
        report["native_after"] = verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        )
        report["state"] = "passed"
        report["completed_at"] = datetime.now(UTC).isoformat()
        encoded = json.dumps(report, indent=2).encode()
        if len(encoded) > 16_777_216:
            raise ValueError("Governance report exceeds acceptance budget")
        write_json(report_path, report)
        if report_path != root / "case.json":
            write_json(root / "case.json", report)
        write_json(
            root / "progress.json",
            {"state": "passed", "report": str(report_path), "sha256": digest(report_path)},
        )
        print("Measured governance case passed:", case, "evidence:", report_path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--scenario", required=True)
    parser.add_argument("--bundle", type=Path)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
