"""Run common workflow definitions through real browser or packaged native clients."""

import argparse
import fcntl
import hashlib
import json
import os
import re
import traceback
import uuid
from copy import copy
from datetime import UTC, datetime
from pathlib import Path

from collaboration_fixture import CollaborationFixture
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_http import FileClient
from native_fixture import digest, write_json
from ui_access import run as access_administration
from ui_accessibility import run as keyboard_zoom
from ui_catalog import run as catalog_processes
from ui_clients import browser_client, desktop_client
from ui_environment import load_manifest
from ui_records import run as records_collaboration
from ui_relocation import configure as relocation_settings
from ui_relocation import run as packaged_relocation
from ui_review import run as schema_review
from ui_sessions import run as session_version
from ui_transfers import run as native_transfers
from ui_transfers import validate_settings as transfer_settings

CASES = {
    "catalog-processes": catalog_processes,
    "schema-review": schema_review,
    "records-collaboration": records_collaboration,
    "keyboard-zoom": keyboard_zoom,
    "access-administration": access_administration,
    "packaged-relocation": packaged_relocation,
    "session-and-version": session_version,
    "native-transfers": native_transfers,
}


class ActionLog(list):
    """Keep completed, value-free actions visible even before a long case ends."""

    def __init__(self, path):
        super().__init__()
        self.path = path

    def append(self, action):
        super().append(action)
        write_json(self.path, self)


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.graphical-fixture/1"
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("Explicit isolated graphical fixture settings required")
    identity = args.environment or settings[args.client + "_environment"]
    environment_manifest = Path(settings["environment_manifest"])
    manifest, environment = load_manifest(environment_manifest, identity, args.client)
    case = args.case or os.environ.get("OPENMIS_SCENARIO_CASE")
    if case is None:
        return suite(args, settings, manifest, environment)
    if case not in CASES:
        raise ValueError("Graphical case is not implemented: " + case)
    if args.client == "browser" and case in manifest["desktop_only_cases"]:
        raise ValueError("This case requires the actual packaged native client")
    fixture_settings = load(Path(settings["fixture_settings"]))
    if fixture_settings.get("fixture_only") is not True:
        raise ValueError("The native graphical fixture must be explicitly isolated")
    if case == "native-transfers":
        transfer_settings(fixture_settings)
    if Path(fixture_settings["ui"]).resolve() != Path(settings["ui"]).resolve():
        raise ValueError("Native services and graphical clients require the same UI build")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "graphical-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid graphical run identity")
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("An absolute non-symlink evidence root is required")
    evidence.mkdir(parents=True, mode=0o700, exist_ok=True)
    root = evidence / run_id
    output = args.report or Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not output.is_absolute() or output.exists():
        raise ValueError("A fresh absolute graphical report is required")
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        root.mkdir(mode=0o700)
        fixture = CollaborationFixture(fixture_settings, root)
        # Bind supporting fixture/transport code as well as the graphical steps.
        sources = {p.name: digest(p) for p in sorted(Path(__file__).parent.glob("*.py"))}
        source_root = root / "scenario-source"
        source_root.mkdir(mode=0o700)
        for name in sources:
            (source_root / name).write_bytes((Path(__file__).parent / name).read_bytes())
        assets = {p.name: digest(p) for p in sorted(Path(settings["ui"]).iterdir()) if p.is_file()}
        report = {
            "format": "openmis.desktop-evidence/1",
            "state": "running",
            "case": case,
            "run_id": run_id,
            "compatibility_certified": False,
            "started_at": datetime.now(UTC).isoformat(),
            "environment": environment,
            "environment_manifest_sha256": digest(environment_manifest),
            "reference": verify_installed_reference(
                fixture.reference,
                load(Path(fixture_settings["profile"])),
                load(Path(fixture_settings["patch_manifest"])),
            ),
            "build": {
                "server_executable_sha256": digest(fixture.executable),
                "ui_sha256": hashlib.sha256(
                    json.dumps(assets, sort_keys=True).encode()
                ).hexdigest(),
                "scenario_sha256": hashlib.sha256(
                    json.dumps(sources, sort_keys=True).encode()
                ).hexdigest(),
            },
            "source_files": sources,
            "ui_files": assets,
        }
        write_json(root / "progress.json", report)
        failure = None
        try:
            fixture.enter()
            client = FileClient(fixture.ready)
            if case == "packaged-relocation":
                settings = relocation_settings(settings, fixture)
            connect = browser_client if args.client == "browser" else desktop_client
            with connect(settings, manifest, environment, fixture) as connected:
                connected.page.actions = ActionLog(root / "graphical-actions.json")
                try:
                    observations = CASES[case](fixture, client, connected)
                except BaseException:
                    # Preserve diagnostics while the actual application is still
                    # open. These fixture-only files remain in the private root.
                    try:
                        connected.page.screenshot(root / "graphical-failure.png")
                        (root / "graphical-failure.txt").write_text(
                            connected.page.evaluate("return document.body.innerText")[:65_536]
                        )
                        if case == "native-transfers":
                            write_json(
                                root / "native-transfer-ipc-failed.json",
                                connected.page.evaluate(
                                    "return window.openmisNativeTransferMetrics || null"
                                ),
                            )
                    except Exception as diagnostic_error:
                        report["diagnostic_failure_type"] = type(diagnostic_error).__name__
                    raise
                finally:
                    write_json(root / "graphical-actions.json", connected.page.actions)
                    write_json(root / "graphical-requests.json", connected.requests)
                    write_json(root / "public-readbacks.json", client.observations)
                    write_json(root / "injected-protocol-faults.json", connected.protocol_faults)
                connected.page.collect_diagnostics()
                connected.errors.extend(connected.page.errors)
                connected.external.extend(connected.page.external)
                if connected.errors or connected.external:
                    raise AssertionError(
                        "Unexpected graphical errors or external requests were observed"
                    )
                report["observations"] = observations
                report["semantic_outcome"] = {
                    k: v for k, v in observations.items() if isinstance(v, bool)
                }
                report["client"] = {
                    "kind": args.client,
                    "implementation": "shared-wasm-ui",
                    "engine": connected.engine,
                    "fabricated_api_replies": bool(connected.protocol_faults),
                    "injected_protocol_faults": connected.protocol_faults,
                    "page_errors": connected.errors,
                    "diagnostic_scope": (
                        "Browser transport and page events; native DOM errors and resource "
                        "observations begin at WebDriver attachment and each navigation. "
                        "Native startup diagnostics are retained in driver.log."
                    ),
                    "unexpected_external_requests": connected.external,
                    "actions": connected.page.actions,
                    "runtime": connected.runtime,
                    "packaged_application": args.client == "desktop",
                    "browser_substitute": False,
                }
                if connected.package:
                    report["client"].update(
                        package_format=connected.package["format"],
                        executable_sha256=connected.package["executable_sha256"],
                    )
                    report["package"] = connected.package
                write_json(root / "graphical-requests.json", connected.requests)
            write_json(root / "public-readbacks.json", client.observations)
        except BaseException as error:
            failure = error
            (root / "failure.txt").write_text(traceback.format_exc())
            report["failure_type"] = type(error).__name__
        finally:
            try:
                fixture.leave()
            except BaseException as error:
                report["handover_failure_type"] = type(error).__name__
                if failure is None:
                    failure = error
            finished_sources = {
                p.name: digest(p) for p in sorted(Path(__file__).parent.glob("*.py"))
            }
            report["source_files_changed_during_run"] = sorted(
                name
                for name in sources.keys() | finished_sources.keys()
                if sources.get(name) != finished_sources.get(name)
            )
            report["source_stable"] = not report["source_files_changed_during_run"]
            report.update(
                state="failed" if failure else "passed", finished_at=datetime.now(UTC).isoformat()
            )
            report["evidence_files"] = [
                {"file": p.name, "sha256": digest(p)}
                for p in sorted(root.iterdir())
                if p.is_file()
                and (
                    p.suffix == ".png"
                    or p.name
                    in {
                        "graphical-requests.json",
                        "public-readbacks.json",
                        "injected-protocol-faults.json",
                        "native-transfer-ipc.json",
                        "native-transfer-source.json",
                    }
                )
            ]
            write_json(root / "progress.json", report)
            write_json(root / "case.json", report)
            if output != root / "case.json":
                write_json(output, report)
        if failure is not None:
            raise RuntimeError(
                f"Graphical case failed; inspect private evidence at {root}"
            ) from None
        print("Measured graphical evidence:", output)
        return report, output


def suite(args, settings, manifest, environment):
    selected = manifest["suites"][args.suite]
    excluded = manifest["desktop_only_cases"] if args.client == "browser" else []
    cases = [name for name in selected if name not in excluded]
    missing = sorted(set(cases) - CASES.keys())
    if missing:
        raise ValueError("The complete graphical suite is not implemented: " + ", ".join(missing))
    identity = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "suite-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,120}", identity):
        raise ValueError("A suite run identity must contain at most 120 safe characters")
    root = Path(settings["evidence_root"])
    output = args.report or Path(
        os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / (identity + ".json")))
    )
    if not root.is_absolute() or root.is_symlink() or not output.is_absolute() or output.exists():
        raise ValueError("A fresh absolute graphical suite report is required")
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    report = {
        "format": "openmis.graphical-suite/1",
        "state": "running",
        "run_id": identity,
        "suite": args.suite,
        "client": args.client,
        "environment": environment,
        "compatibility_certified": False,
        "started_at": datetime.now(UTC).isoformat(),
        "cases": [],
        "not_applicable": [name for name in selected if name in excluded],
        "deferred": [],
    }
    previous = os.environ.get("OPENMIS_SCENARIO_RUN_ID")
    previous_report = os.environ.pop("OPENMIS_SCENARIO_REPORT", None)
    failed = True
    try:
        for name in cases:
            os.environ["OPENMIS_SCENARIO_RUN_ID"] = identity + "-" + name
            child = copy(args)
            child.case, child.report = name, None
            measured, path = run(child)
            if not measured["source_stable"]:
                raise ValueError("Suite qualification requires unchanged scenario sources")
            if report["cases"] and measured["build"] != report["build"]:
                raise ValueError("Suite cases must use identical UI and scenario sources")
            report["build"] = measured["build"]
            report["cases"].append({"case": name, "report": str(path), "sha256": digest(path)})
            if measured["observations"].get("release_qualification") == "deferred-to-US7":
                report["deferred"].append(name)
            write_json(output, report)
        failed = False
    finally:
        if previous is None:
            os.environ.pop("OPENMIS_SCENARIO_RUN_ID", None)
        else:
            os.environ["OPENMIS_SCENARIO_RUN_ID"] = previous
        if previous_report is not None:
            os.environ["OPENMIS_SCENARIO_REPORT"] = previous_report
        report.update(
            state="failed" if failed else "passed", finished_at=datetime.now(UTC).isoformat()
        )
        write_json(output, report)
    print("Measured graphical suite:", output)
    return report, output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client", choices=["browser", "desktop"], required=True)
    parser.add_argument("--suite", choices=["core", "desktop"], required=True)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--environment")
    parser.add_argument("--case")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    try:
        settings = load(args.settings)
        if args.client == "browser":
            os.environ["PLAYWRIGHT_BROWSERS_PATH"] = settings["browser_cache"]
            os.environ["LD_LIBRARY_PATH"] = settings["browser_library_path"]
            extra = settings.get("browser_extra_environment", {})
            if set(extra) - {"FONTCONFIG_FILE", "LANG", "LC_ALL"}:
                raise ValueError("Unsupported browser fixture environment option")
            os.environ.update(extra)
        run(args)
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Graphical scenario failed: {error}\nNo suite acceptance was recorded.\n")


if __name__ == "__main__":
    main()
