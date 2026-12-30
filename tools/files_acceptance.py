"""Collect completed T109 case evidence; missing or changed results cannot pass."""

import argparse
import json
from datetime import UTC, datetime
from pathlib import Path

from native_fixture import digest, write_json

REQUIRED = {
    "transfer-manifests",
    "transfer-chunks",
    "transfer-ranges-ownership",
    "transfer-cancellation-expiry",
    "transfer-guided-registration",
    "transfer-large",
    "files-service-smoke",
    "files-control-persistence-smoke",
    "files-native-distinction",
    "files-native-lifecycle",
    "files-native-snapshots",
    "files-native-denials",
    "files-partial-publication-readers",
    "files-failed-fence",
    "files-inaccessible-participant",
    "search-predicates",
    "search-cursors",
    "search-authorization-readiness",
    "ui-search-navigation",
    "ui-search-states",
    "ui-file-panels",
    "ui-file-selection-progress",
    "ui-transfer-interruption",
    "ui-search-files-accessibility",
} | {
    "files-crash-" + point
    for point in (
        "before_prepare",
        "after_first_prepare",
        "after_all_prepares",
        "after_staging_fsync",
        "after_decision",
        "after_main_commit",
        "after_pathinfo_commit",
        "after_storage_before_image",
        "after_storage_after_image",
        "after_publication",
        "response_lost",
    )
}


def collect(workspace, progress):
    if not workspace.is_absolute() or not workspace.is_dir():
        raise ValueError("An explicit absolute workspace is required")
    inventory = json.loads(progress.read_text())
    if (
        inventory.get("format") != "openmis.task-validation-progress/1"
        or inventory.get("task") != "T109"
    ):
        raise ValueError("T109 validation progress is required")
    selected = {}
    for entry in inventory["passed_cases"]:
        name = entry["case"]
        if name not in REQUIRED:
            continue
        if name in selected:
            raise ValueError("Ambiguous selected case: " + name)
        path = workspace / entry["report"]
        if not path.is_relative_to(workspace) or ".." in path.parts or path.is_symlink():
            raise ValueError("Evidence must be a regular file within the selected workspace")
        if digest(path) != entry["sha256"]:
            raise ValueError("Changed case evidence: " + name)
        report = json.loads(path.read_text())
        if (
            report.get("format") != "openmis.files-evidence/1"
            or report.get("state") != "passed"
            or report.get("fixture_only") is not True
            or report.get("case") != name
            or report.get("run_id") != entry["run_id"]
            or report.get("executable_sha256") != entry["executable_sha256"]
            or report.get("source_files") != entry["source_files"]
            or report.get("before", {}).get("schema") != report.get("after", {}).get("schema")
            or not report.get("before", {}).get("schema")
            or not report.get("transitions")
            or report.get("failure_type")
            or report.get("handover_failure_type")
        ):
            raise ValueError("Incomplete or failed case evidence: " + name)
        if name.startswith("ui-") and (
            report.get("client", {}).get("kind") != "browser"
            or report["client"].get("fabricated_api_replies") is not False
            or report["client"].get("page_errors") != []
            or report["client"].get("unexpected_external_requests") != []
        ):
            raise ValueError("Native browser evidence is required: " + name)
        selected[name] = dict(
            entry, started_at=report["started_at"], finished_at=report["finished_at"]
        )
    missing = sorted(REQUIRED - selected.keys())
    if missing:
        raise ValueError("Required native cases have not passed: " + ", ".join(missing))
    checks = []
    for entry in inventory["checks"]:
        path = workspace / entry["log"]
        if (
            not path.is_relative_to(workspace)
            or ".." in path.parts
            or path.is_symlink()
            or digest(path) != entry["sha256"]
        ):
            raise ValueError("Missing or changed validation log")
        checks.append(entry)
    return {
        "format": "openmis.story-acceptance/1",
        "story": "US4",
        "task": "T109",
        "state": "passed",
        "recorded_at": datetime.now(UTC).isoformat(),
        "fixture_only": True,
        "compatibility_certified": False,
        "scope": "Recorded native search/file/recovery cases and shared browser workflows; each case identifies its actual executable and scenario source versions.",
        "limits": [
            "Final compatibility certification requires T150 and its full current-build matrix.",
            "Packaged desktop and complete SDK parity are qualified by their later story gates.",
            "Whole-process RSS is recorded by the large workload; it is not an isolated payload-allocation measurement or the full T143 performance qualification.",
            "Archived metadata/read availability is tested; archive backend operation is not qualified.",
        ],
        "case_count": len(selected),
        "cases": [selected[name] for name in sorted(selected)],
        "validation_logs": checks,
        "input": {"progress": str(progress), "sha256": digest(progress)},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", type=Path, required=True)
    parser.add_argument("--progress", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = collect(args.workspace, args.progress)
    if args.output.exists():
        raise ValueError("A fresh acceptance output is required")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    write_json(args.output, report)
    print("T109 story evidence:", args.output)


if __name__ == "__main__":
    main()
