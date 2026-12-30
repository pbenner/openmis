"""Native search/file evidence. Unsupported cases never report acceptance."""

import argparse
import fcntl
import os
import re
import uuid
from datetime import UTC, datetime
from pathlib import Path

from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_browser import selection as browser_selection
from files_browser_accessibility import run as browser_accessibility
from files_browser_panels import run as browser_panels
from files_browser_search import navigation as search_navigation
from files_browser_search_states import run as search_states
from files_cancellation import run as cancellation
from files_chunks import run as chunks
from files_crash import run as crash
from files_failed_recovery import run as failed_recovery
from files_fixture import FilesFixture
from files_guided import run as guided
from files_http import FileClient
from files_interruption import run as interruption
from files_large import SIZE as LARGE_BYTES
from files_large import run as large
from files_lifecycle_observations import preservation_probe
from files_manifests import run as manifests
from files_native_denials import run as native_denials
from files_native_distinction import run as native_distinction
from files_native_lifecycle import run as native_lifecycle
from files_native_snapshots import run as native_snapshots
from files_persistence import run as persistence
from files_ranges import run as ranges
from files_search_authorization import run as search_authorization
from files_search_cursors import run as search_cursors
from files_search_predicates import run as search_predicates
from files_smoke import native_readback
from files_smoke import run as smoke
from native_fixture import digest, write_json

CASES = {
    "files-service-smoke": smoke,
    "files-control-persistence-smoke": persistence,
    "ui-file-selection-progress": browser_selection,
    "ui-file-panels": browser_panels,
    "ui-search-files-accessibility": browser_accessibility,
    "ui-search-navigation": search_navigation,
    "ui-search-states": search_states,
    "ui-transfer-interruption": interruption,
    "transfer-manifests": manifests,
    "transfer-chunks": chunks,
    "transfer-ranges-ownership": ranges,
    "transfer-cancellation-expiry": cancellation,
    "transfer-large": large,
    "transfer-guided-registration": guided,
    "search-predicates": search_predicates,
    "search-cursors": search_cursors,
    "search-authorization-readiness": search_authorization,
    "files-native-lifecycle": native_lifecycle,
    "files-native-distinction": native_distinction,
    "files-native-preservation-probe": preservation_probe,
    "files-native-denials": native_denials,
    "files-native-snapshots": native_snapshots,
    "files-partial-publication-readers": crash,
    "files-failed-fence": failed_recovery,
    "files-inaccessible-participant": failed_recovery,
}
CASES.update(
    {
        "files-crash-" + point: crash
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
)


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.files-scenarios/1"
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("Explicit isolated file scenario settings required")
    case = os.environ.get("OPENMIS_SCENARIO_CASE")
    if case not in CASES:
        raise ValueError(
            "Select an implemented file case; full US4 acceptance is not yet available"
        )
    if case in {"search-authorization-readiness", "ui-search-states"}:
        settings["background_projection"] = False
    size_allowed = (
        args.size_bytes == LARGE_BYTES
        if case == "transfer-large"
        else 0 < args.size_bytes <= 8_388_608
    )
    if args.browser != case.startswith("ui-") or not size_allowed:
        raise ValueError(
            "Select the case's actual client and payload budget (10 GiB for transfer-large; at most one chunk otherwise)"
        )
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "files-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid file scenario run identity")
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("Absolute non-symlink evidence root required")
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    root = evidence / run_id
    root.mkdir(mode=0o700)
    report_path = Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not report_path.is_absolute() or report_path.exists():
        raise ValueError("Fresh absolute evidence report required")
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fixture = FilesFixture(settings, root)
        profile, patch = load(Path(settings["profile"])), load(Path(settings["patch_manifest"]))
        report = {
            "format": "openmis.files-evidence/1",
            "fixture_only": True,
            "case": case,
            "run_id": run_id,
            "state": "running",
            "compatibility_certified": False,
            "started_at": datetime.now(UTC).isoformat(),
            "executable_sha256": digest(fixture.executable),
            "preservation_max_total_file_bytes": fixture.preservation_budget,
            "adapter_revision": profile["adapter_revision"],
            "reference": verify_installed_reference(fixture.reference, profile, patch),
            "source_files": {
                p.name: digest(p)
                for p in sorted(Path(__file__).parent.glob("*.py"))
                if p.name.startswith(
                    ("files_", "governance_", "fixture_transport", "compatibility_")
                )
            },
        }
        write_json(root / "progress.json", report)
        before = fixture.preserve()
        report["before"] = {"schema": before["schema"]}
        failure = None
        try:
            fixture.enter()
            client = FileClient(fixture.ready)
            observed = CASES[case](fixture, client, args.size_bytes)
            # Keep each scenario's independent preservation observations beside
            # the harness's schema comparison, without replacing either one.
            for phase in ("before", "after"):
                preservation = observed.pop(phase, {})
                if not isinstance(preservation, dict) or "schema" in preservation:
                    raise ValueError(
                        "Scenario preservation must not replace harness schema evidence"
                    )
                report.setdefault(phase, {}).update(preservation)
            report.update(observed)
            write_json(root / "before-handover.json", report)
        except BaseException as error:
            failure = error
            report["failure_type"] = type(error).__name__
        finally:
            if "client" in locals():
                write_json(root / "http-observations.json", client.observations)
            if hasattr(fixture, "client_observations"):
                write_json(root / "additional-http-observations.json", fixture.client_observations)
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
        if case == "files-service-smoke":
            report["native_bytes"] = native_readback(fixture, report)
        report["after"]["schema"] = fixture.preserve()["schema"]
        assert report["before"]["schema"] == report["after"]["schema"]
        report["transitions"] = fixture.cycles.transitions
        report["state"] = "passed"
        report["finished_at"] = datetime.now(UTC).isoformat()
        write_json(root / "case.json", report)
        if report_path != root / "case.json":
            write_json(report_path, report)
        print("Native file scenario evidence:", report_path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--size-bytes", type=int, required=True)
    parser.add_argument("--include-afs-lifecycle", action="store_true")
    parser.add_argument("--browser", action="store_true")
    run(parser.parse_args())


if __name__ == "__main__":
    main()
