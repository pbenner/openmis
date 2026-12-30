"""Assemble US5 only from complete, hash-bound native and graphical observations."""

import argparse
import json
from datetime import UTC, datetime
from pathlib import Path

from native_fixture import digest, write_json

REQUIRED = (
    {
        "collaboration-stale-edits",
        "collaboration-lost-response",
        "collaboration-lock-revocation",
        "collaboration-lifecycle",
        "ui-collaboration-reconciliation",
        "ui-collaboration-retry",
        "ui-collaboration-history",
        "ui-collaboration-lifecycle",
        "ui-collaboration-revocation",
        "recovery-idempotency-replicas-and-pruning",
        "recovery-stale-live-owner",
        "recovery-storage-fence-denied",
        "recovery-participant-inaccessible",
        "recovery-partial-publication-readers",
    }
    | {
        "recovery-" + p
        for p in (
            "intent-durable",
            "before-prepare",
            "after-first-prepare",
            "after-all-prepares",
            "after-decision",
            "after-first-resolution",
            "after-all-resolutions",
            "after-publication",
            "response-lost",
        )
    }
    | {
        "recovery-file-" + p
        for p in (
            "after-staging-fsync",
            "before-prepare",
            "after-first-prepare",
            "after-all-prepares",
            "after-decision",
            "after-main-commit",
            "after-pathinfo-commit",
            "after-storage-before-image",
            "after-storage-after-image",
            "after-publication",
            "response-lost",
        )
    }
)


def bound(workspace, entry, field):
    path = workspace / entry[field]
    if (
        not path.is_relative_to(workspace)
        or ".." in path.parts
        or path.is_symlink()
        or not path.is_file()
        or digest(path) != entry["sha256"]
    ):
        raise ValueError("Missing, external or changed evidence: " + field)
    return path


def collect(workspace, inventory):
    if not workspace.is_absolute() or not workspace.is_dir():
        raise ValueError("An explicit absolute workspace is required")
    data = json.loads(inventory.read_text())
    if data.get("format") != "openmis.task-validation-progress/1" or data.get("task") != "T116":
        raise ValueError("T116 validation inventory required")
    cases = {}
    for entry in data["passed_cases"]:
        name = entry["case"]
        if name not in REQUIRED or name in cases:
            raise ValueError("Unknown or duplicate selected case")
        report = json.loads(bound(workspace, entry, "report").read_text())
        if (
            report.get("format") != "openmis.collaboration-evidence/1"
            or report.get("state") != "passed"
            or report.get("fixture_only") is not True
            or report.get("compatibility_certified") is not False
            or report.get("case") != name
            or report.get("run_id") != entry["run_id"]
            or report.get("executable_sha256") != entry["executable_sha256"]
            or report.get("source_files") != entry["source_files"]
            or not report.get("ui_files")
            or not report.get("adapter_revision")
            or not report.get("before", {}).get("schema")
            or report["before"]["schema"] != report.get("after", {}).get("schema")
            or not report.get("transitions")
            or report.get("unresolved_participants") != []
            or report.get("failure_type")
            or report.get("handover_failure_type")
        ):
            raise ValueError("Failed or incomplete collaboration case: " + name)
        for field in ("unrelated_records", "unrelated_history", "committed_files"):
            pair = report.get("preservation", {}).get(field, {})
            if not pair.get("before") or pair["before"] != pair.get("after"):
                raise ValueError("Native preservation did not pass: " + field)
        if name.startswith("ui-"):
            graphical = report.get("client", {})
            if (
                graphical.get("kind") != "browser"
                or graphical.get("implementation") != "shared-wasm-ui"
                or not graphical.get("version")
                or not graphical.get("actions")
                or graphical.get("fabricated_api_replies") is not False
                or graphical.get("page_errors") != []
                or graphical.get("unexpected_external_requests") != []
            ):
                raise ValueError("Actual passing browser evidence is required")
        cases[name] = dict(
            entry, started_at=report["started_at"], finished_at=report["finished_at"]
        )
    if set(cases) != REQUIRED:
        raise ValueError(
            "Required native cases have not passed: " + ", ".join(sorted(REQUIRED - cases.keys()))
        )
    if not data.get("checks"):
        raise ValueError("Completed validation logs required")
    for check in data["checks"]:
        bound(workspace, check, "log")
        if check.get("exit_code") != 0:
            raise ValueError("A required validation command failed")
    return {
        "format": "openmis.story-acceptance/1",
        "story": "US5",
        "task": "T116",
        "state": "passed",
        "recorded_at": datetime.now(UTC).isoformat(),
        "fixture_only": True,
        "compatibility_certified": False,
        "case_count": len(cases),
        "cases": [cases[k] for k in sorted(cases)],
        "validation_logs": data["checks"],
        "input": {"progress": str(inventory), "sha256": digest(inventory)},
        "assembler_sha256": digest(Path(__file__)),
        "scope": "Public native collaboration, physically fenced crash recovery, exact replay, shared browser reconciliation, authorization, history and lifecycle with Java handback.",
        "limits": [
            "Each case identifies its measured executable and source versions; T150 requires the full current-build compatibility suite.",
            "Packaged Linux desktop and complete SDK parity remain separate story gates.",
            "Synthetic fixture identities and source catalogs do not qualify production authentication or upstream review authority.",
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("workspace", "inventory", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    if not args.output.is_absolute() or args.output.exists():
        raise ValueError("A fresh absolute acceptance output is required")
    report = collect(args.workspace, args.inventory)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    write_json(args.output, report)
    print("Measured US5 acceptance retained:", args.output)


if __name__ == "__main__":
    main()
