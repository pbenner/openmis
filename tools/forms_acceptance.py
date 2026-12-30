"""Freeze only passing, mutually consistent native/browser US3 evidence."""

import argparse
from pathlib import Path

from compatibility_scenarios import load
from forms_scenarios import CASES
from native_fixture import digest, write_json


def reference_identity(reference):
    """Handover replaces processes while preserving the measured native build."""
    return {
        **reference,
        "libraries": {
            name: {k: v for k, v in library.items() if k not in ("worker_id", "worker_started_at")}
            for name, library in reference["libraries"].items()
        },
    }


def run(args):
    if not args.output.is_absolute() or args.output.exists() or len(args.reports) != len(CASES):
        raise ValueError("A fresh absolute output and exactly three case reports are required")
    reports = [load(p) for p in args.reports]
    if {r["case"] for r in reports} != set(CASES):
        raise ValueError("All form scenario cases are required")
    baseline = reports[0]
    for r in reports:
        if (
            r["format"] != "openmis.forms-evidence/1"
            or r["state"] != "passed"
            or not r["fixture_only"]
        ):
            raise ValueError("Only passed fixture observations can be assembled")
        for key in ("executable_sha256", "source_files", "ui_files", "inputs"):
            if r[key] != baseline[key]:
                raise ValueError("Form cases do not describe the same inputs: " + key)
        for key in ("reference", "native_after"):
            if reference_identity(r[key]) != reference_identity(baseline["reference"]):
                raise ValueError("Native build changed across a case or handover")
        for key in (
            "unrelated_records_unchanged",
            "unrelated_history_unchanged",
            "committed_files_unchanged",
        ):
            if r["native_preservation"][key] is not True:
                raise ValueError("Native preservation did not pass")
        if r["before"]["schema"] != r["after"]["schema"]:
            raise ValueError("Native schema changed")
    source = Path(__file__).parent
    # This assembler is not executed by the measured scenario. Retain its own
    # identity separately; the original case documents keep their full inventory.
    measured_sources = {
        name: checksum
        for name, checksum in baseline["source_files"].items()
        if name != Path(__file__).name
    }
    for name, checksum in measured_sources.items():
        if digest(source / name) != checksum:
            raise ValueError("Scenario implementation changed after the measured runs")
    write_json(
        args.output,
        {
            "format": "openmis.us3-acceptance/1",
            "fixture_only": True,
            "full_compatibility_certified": False,
            "production_admission": False,
            "reference": reference_identity(baseline["reference"]),
            "assembler_sha256": digest(Path(__file__)),
            "executable_sha256": baseline["executable_sha256"],
            "source_files": measured_sources,
            "ui_files": baseline["ui_files"],
            "inputs": baseline["inputs"],
            "cases": [
                {
                    "case": r["case"],
                    "run_id": r["run_id"],
                    "report": str(path),
                    "sha256": digest(path),
                    "state": "passed",
                }
                for path, r in zip(args.reports, reports, strict=True)
            ],
            "scope": "Packaged shared browser forms, real public HTTP, physically fenced native writes, durable recovery, control-only context and independent Java readback; original synthetic supplied metadata",
        },
    )
    print("Measured US3 acceptance retained:", args.output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", nargs="+", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
