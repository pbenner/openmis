"""Run an exact warm load profile on an explicitly prepared owned local fixture."""

import argparse
import fcntl
import json
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path

from compatibility_fixture import private
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_http import FileClient
from load_configuration import read_json, validate_plan
from load_fixture import LoadFixture
from load_native import Native
from load_run_evidence import finish_report, schema_snapshot, verify_java, wait_for_search
from load_seed import seed
from load_seed_files import seed_files
from load_timings import coordinator_timings
from native_fixture import digest, write_json


def run_owned(args):
    workspace = Path(__file__).resolve().parents[1]
    settings = read_json(args.settings, private=True)
    if (
        not args.root.is_absolute()
        or args.root.exists()
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("A fresh absolute owned load-run root is required")
    if (
        settings.get("load_metrics") is not True
        or settings.get("access_administration") is not True
    ):
        raise ValueError("Explicit fixture metrics and native access bindings are required")
    executable = Path(settings["executable"])
    if not executable.is_absolute() or not executable.is_file():
        raise ValueError("An absolute frozen worker is required")
    selection = [
        str(executable),
        "load",
        "--profile",
        args.profile,
        "--api-replicas",
        "1" if args.profile == "baseline" else "4",
    ]
    if args.terminate_one_replica:
        selection.append("--terminate-one-replica")
    plan = json.loads(
        subprocess.run(
            selection + ["--describe"], check=True, text=True, capture_output=True
        ).stdout
    )
    validate_plan(plan, read_json(workspace / "fixtures/manifests/load-profiles.json"))
    args.root.mkdir(mode=0o700)
    fixture = LoadFixture(settings, args.root)
    sources = {p.name: digest(p) for p in (workspace / "tools").glob("load_*.py")}
    report = {
        "format": "openmis.local-load-run/1",
        "state": "failed",
        "integrity_state": "unrun",
        "fixture_only": True,
        "performance_acceptance": False,
        "compatibility_certified": False,
        "reference_environment_verified": False,
        "measurement_performed": False,
        "scope": "Exact warm profile on unconstrained local processes and private sockets",
        "started_at": datetime.now(UTC).isoformat(),
        "plan": plan,
        "worker_sha256": digest(executable),
        "measurement_sources": sources,
        "reference": verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        ),
    }
    catalog_queries = read_json(settings["catalog_queries"])
    before = schema_snapshot(fixture.reference, catalog_queries)
    report["schema_before"] = before
    error = None
    measurement_path = args.root / "measurement.json"

    def progress(phase):
        write_json(
            args.root / "progress.json",
            {"state": "running", "phase": phase, "profile": args.profile},
        )
        print("Local load: " + phase, flush=True)

    try:
        progress("native seeding")
        fixture.enter()
        inventory_path, inventory, _receipt = seed(fixture, plan["record_count"])
        progress("file metadata preparation")
        report["file_metadata_seed"] = seed_files(fixture, inventory)
        progress("API and search preparation")
        apis, sessions_path = fixture.start_load_apis(plan["api_replicas"], plan["sessions"])
        report["search_preparation"] = wait_for_search(FileClient(fixture.ready))
        fixture.start_load_workers()
        metrics_path = args.root / "metrics-settings.json"
        private(metrics_path, json.dumps(fixture.metric_bindings()) + "\n")
        load_path = args.root / "load-settings.json"
        private(
            load_path,
            json.dumps(
                {
                    "format": "openmis.load-fixture/1",
                    "fixture_only": True,
                    "python": sys.executable,
                    "inventory": str(inventory_path),
                    "sessions": str(sessions_path),
                    "apis": apis,
                    "metrics": str(metrics_path),
                    "seed": 143,
                    "report": str(measurement_path),
                }
            )
            + "\n",
        )
        progress("warmup and measurement")
        with (args.root / "executor.log").open("xb") as output:
            child = subprocess.Popen(
                selection
                + [
                    "--root",
                    str(workspace),
                    "--settings",
                    str(load_path),
                    "--report",
                    str(measurement_path),
                ],
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=subprocess.STDOUT,
            )
            try:
                report["executor_exit_code"] = child.wait()
            finally:
                if child.poll() is None:
                    child.terminate()
                    child.wait(timeout=30)
        measurement = read_json(measurement_path, max_bytes=64 * 1024**2)
        report["measurement_performed"] = measurement["measurement_performed"]
        report["workload_target_state"] = measurement["state"]
        report["measurement"] = {"path": str(measurement_path), "sha256": digest(measurement_path)}
        progress("normal handback and independent Java readback")
        fixture.stop_load_processes()
        fixture.leave()
        report["writer_handback_completed"] = True
        journal = measurement_path.with_name(measurement_path.name + ".evidence") / "intents.sqlite"
        report["java_readback"] = verify_java(
            fixture.reference,
            journal,
            inventory["mutation_property"],
            args.root / "java-readback.jsonl",
        )
        after = schema_snapshot(fixture.reference, catalog_queries)
        report["schema_after"] = after
        if before != after:
            raise ValueError("Native schemas changed during the local profile")
        report["source_stable"] = sources == {
            p.name: digest(p) for p in (workspace / "tools").glob("load_*.py")
        }
        if not report["source_stable"] or digest(executable) != report["worker_sha256"]:
            raise ValueError("Measured source or executable changed during execution")
        if measurement.get("effects", {}).get("state") != "passed":
            raise ValueError("Full native effect verification did not pass")
        report["integrity_state"] = "passed"
        report["coordinator_timings"] = coordinator_timings(
            args.root, journal, Native(read_json(metrics_path, private=True)).rows
        )
        # A failed latency/error target remains failed after a successful handback.
        report["state"] = measurement["state"]
    except BaseException as caught:
        error = caught
        report.update(state="failed", failure_type=type(caught).__name__)
    finally:
        try:
            fixture.stop_load_processes()
            fixture.leave()
            report["writer_handback_completed"] = True
        except BaseException as cleanup:
            report.update(
                state="failed",
                handover_failure_type=type(cleanup).__name__,
                retained_writer_epoch=fixture.writer["epoch"] if fixture.writer else None,
            )
            if error is None:
                error = cleanup
        report["finished_at"] = datetime.now(UTC).isoformat()
        report["transitions"] = fixture.cycles.transitions
        finish_report(args.root, report)
    print("Local profile report: " + str(args.root / "run.json"), flush=True)
    if error is not None:
        raise error
    return report["state"] == "passed"


def run(args):
    settings = read_json(args.settings, private=True)
    evidence = Path(settings["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("An absolute owned fixture evidence root is required")
    evidence.mkdir(mode=0o700, exist_ok=True)
    # Share the existing file-scenario lock: both harnesses own the same native
    # installation, even when their individual report directories are different.
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return run_owned(args)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--profile", choices=("baseline", "scaled"), required=True)
    parser.add_argument("--terminate-one-replica", action="store_true")
    raise SystemExit(0 if run(parser.parse_args()) else 1)


if __name__ == "__main__":
    main()
