"""Measured native SDK scenarios. Incomplete operation coverage never passes."""

import argparse
import fcntl
import os
import re
import uuid
from datetime import UTC, datetime
from pathlib import Path
from urllib.parse import quote

from compatibility_definition_comparison import definitions
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_crash import sha
from files_lifecycle_observations import comparison, native_tree, oracle
from forms_readback import read as native_records
from governance_native import read_native, read_openmis
from native_fixture import digest, write_json
from native_lifecycle_physical import datastore_base
from sdk_access_cases import run as access
from sdk_access_native import finish as finish_access_roundtrip
from sdk_access_permissions import run as access_permissions
from sdk_access_roundtrip import run as access_roundtrip
from sdk_boundary_cases import run as boundaries
from sdk_client_fixture import SDKClient
from sdk_coverage import coverage, require_complete
from sdk_file_cases import run as files
from sdk_fixture import SDKFixture
from sdk_governance_cases import catalog_update
from sdk_governance_cases import run as governance
from sdk_negative_cases import run as negative_cases
from sdk_record_cases import run as records
from sdk_service_cases import assessment, authentication, handover
from ui_proxy import relay

SURFACES = ("rust-async", "rust-blocking", "python-sync", "python-async")


def services(fixture, clients):
    results = {}
    for surface, client in clients.items():
        print("Native SDK authentication:", surface, flush=True)
        auth = authentication(fixture, client)
        print("Native SDK fresh assessment:", surface, flush=True)
        report = assessment(fixture, client)
        results[surface] = {"authentication": auth, "assessment": report}
    for surface, client in clients.items():
        print("Native SDK handover request:", surface, flush=True)
        results[surface]["handover"] = handover(fixture, client, report)
    return results


def records_files(fixture, clients):
    results = {}
    for surface, client in clients.items():
        print("Native SDK records:", surface, flush=True)
        data = records(fixture, client)
        print("Native SDK files:", surface, flush=True)
        file_result = files(fixture, client, data)
        print("Native SDK access:", surface, flush=True)
        results[surface] = {
            "records": data["record_checks"],
            "files": file_result,
            "access": access(fixture, client),
        }
        write_json(client.root / "native-records-files-access.json", results[surface])
    return results


def governance_cases(fixture, clients):
    results = {}
    for surface, client in clients.items():
        print("Native SDK governance:", surface, flush=True)
        results[surface], quality = governance(fixture, client)
    catalog_update(fixture, clients, results, quality)
    for surface, result in results.items():
        assert set(result) == {f"G{i:02}" for i in range(1, 15)}
        write_json(clients[surface].root / "native-governance.json", result)
    fixture.sdk_definitions = read_openmis(next(iter(clients.values())))
    return results


def conformance(fixture, clients):
    governance_result = governance_cases(fixture, clients)
    records_result = records_files(fixture, clients)
    fixture.sdk_definitions = read_openmis(next(iter(clients.values())))
    service_result = services(fixture, clients)
    print("Native SDK structured negative responses", flush=True)
    negative_cases(fixture, clients)
    result = {}
    for surface, client in clients.items():
        measured = coverage(client, client.catalog)
        result[surface] = {
            "records": records_result[surface]["records"],
            "files": records_result[surface]["files"],
            "access": records_result[surface]["access"],
            "governance": governance_result[surface],
            "services": service_result[surface],
            "operations": measured,
        }
        write_json(client.root / "operation-coverage.json", measured)
        require_complete(measured)
    return result


CASES = {
    "access-effective-permissions": access_permissions,
    "access-native-roundtrip": access_roundtrip,
    "sdk-native-services": services,
    "sdk-native-records-files": records_files,
    "sdk-native-governance": governance_cases,
    "sdk-operation-conformance": conformance,
    "sdk-client-boundaries": boundaries,
}


def run(args):
    settings = load(args.settings)
    if (
        settings.get("format") != "openmis.sdk-scenarios/1"
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("Explicit isolated SDK settings required")
    surfaces = args.clients.split(",")
    if not surfaces or len(set(surfaces)) != len(surfaces) or not set(surfaces) <= set(SURFACES):
        raise ValueError("A unique selection of installed SDK surfaces is required")
    case = os.environ.get("OPENMIS_SCENARIO_CASE", "sdk-operation-conformance")
    if case not in CASES:
        raise ValueError("This native SDK case is not assembled; no acceptance is claimed")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "sdk-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid SDK scenario identity")
    native = load(Path(settings["fixture_settings"]))
    evidence = Path(native["evidence_root"])
    if not evidence.is_absolute() or evidence.is_symlink():
        raise ValueError("Absolute non-symlink evidence root required")
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    root = evidence / run_id
    root.mkdir(mode=0o700)
    output = Path(os.environ.get("OPENMIS_SCENARIO_REPORT", str(root / "case.json")))
    if not output.is_absolute() or output.exists():
        raise ValueError("Fresh absolute evidence report required")
    catalog = load(Path(settings["catalog"]))
    operations = {
        op["operationId"]
        for methods in catalog["paths"].values()
        for op in methods.values()
        if isinstance(op, dict) and "operationId" in op
    }
    if len(operations) != 96:
        raise ValueError("The declared SDK operation catalog changed")
    driver = load(Path(settings["driver_manifest"]))
    fixture = SDKFixture(native, root)
    with (
        (evidence / "scenario.lock").open("a") as lock,
        (fixture.reference.root / "private/sdk-scenarios.lock").open("a") as native_lock,
    ):
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fcntl.flock(native_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        profile, patch = load(Path(native["profile"])), load(Path(native["patch_manifest"]))
        report = {
            "format": "openmis.automation-evidence/1",
            "fixture_only": True,
            "compatibility_certified": False,
            "state": "running",
            "case": case,
            "run_id": run_id,
            "started_at": datetime.now(UTC).isoformat(),
            "executable_sha256": digest(fixture.executable),
            "source_files": {
                str(p.name): digest(p) for p in sorted(Path(__file__).parent.glob("sdk_*.py"))
            },
            "client_builds": driver,
            "selected_clients": surfaces,
            "reference": verify_installed_reference(fixture.reference, profile, patch),
            "before": {"schema": fixture.preserve()["schema"]},
        }
        write_json(root / "progress.json", report)
        failure, clients = None, {}
        try:
            fixture.enter()
            with relay(fixture.ready) as bridge:
                try:
                    for surface in surfaces:
                        directory = root / (surface + " Größe")
                        directory.mkdir(mode=0o700)
                        clients[surface] = SDKClient(
                            fixture.ready,
                            "fixture_admin",
                            surface=surface,
                            driver=driver,
                            python=Path(settings["installed_python"]),
                            relay=bridge,
                            root=directory,
                            catalog=catalog,
                        )
                    result = CASES[case](fixture, clients)
                    if case.startswith("access-"):
                        report.update(result)
                        report["clients"] = {
                            surface: {"measured_calls": len(client.calls)}
                            for surface, client in clients.items()
                        }
                    else:
                        report["clients"] = result
                finally:
                    report["requests"] = bridge.requests
                    report["relay_errors"] = bridge.errors
                    report["calls"] = {surface: client.calls for surface, client in clients.items()}
                    for client in clients.values():
                        client.close()
        except BaseException as error:
            failure = error
            report["failure_type"] = type(error).__name__
        finally:
            write_json(root / "before-handback.json", report)
            try:
                fixture.leave()
            except BaseException as error:
                report["handback_failure_type"] = type(error).__name__
                if failure is None:
                    failure = error
            report["fresh_assessments"] = fixture.inspections
            report["transitions"] = fixture.cycles.transitions
            if failure is not None:
                report.update(state="failed", finished_at=datetime.now(UTC).isoformat())
                write_json(root / "failure.json", report)
                write_json(output, report)
        if failure is not None:
            raise failure
        try:
            report["after"] = {"schema": fixture.preserve()["schema"]}
            assert report["before"]["schema"] == report["after"]["schema"]
            report["native_readback"] = verify_installed_reference(
                fixture.reference, profile, patch
            )
            if case == "access-native-roundtrip":
                finish_access_roundtrip(fixture, report)
            if case in {
                "sdk-native-records-files",
                "sdk-operation-conformance",
                "sdk-client-boundaries",
            }:
                native = oracle(fixture)
                try:
                    for result in report["clients"].values():
                        result["native_afs"] = comparison(
                            native_tree(native, result["files"]["owner"]),
                            result["files"]["afs_tree"],
                        )
                        expected = result["records"]["record"]
                        actual = native_records(fixture.reference, [expected["id"]])[expected["id"]]
                        assert {key: actual[key] for key in expected} == expected
                        result["native_record"] = actual
                        if "dataset" not in result["files"]:
                            continue
                        dataset = result["files"]["dataset"]
                        stores = fixture.reference.rows(
                            "openbis_prod",
                            "SELECT s.code FROM data_stores s JOIN data_all d ON s.id=d.dast_id WHERE d.code='"
                            + dataset.replace("'", "''")
                            + "'",
                        )
                        assert len(stores) == 1
                        base = datastore_base(fixture.reference, stores[0]["code"])
                        observed = {}
                        for logical_path, expected_sha in result["files"]["dataset_sha256"].items():
                            status, raw = native.http(
                                "GET",
                                base + quote(dataset, safe="") + "/" + quote(logical_path, safe=""),
                                {"sessionID": native.token},
                            )
                            assert status == 200 and sha(raw) == expected_sha
                            observed[logical_path] = {"status": status, "sha256": sha(raw)}
                        result["native_dss"] = observed
                finally:
                    fixture.reference.rpc("logout", [native.token])
            if case in {"sdk-native-governance", "sdk-operation-conformance"}:
                comparison_result = definitions(
                    read_native(fixture.reference), fixture.sdk_definitions
                )
                assert comparison_result["native"] == comparison_result["openmis"]
                report["native_definition_readback"] = comparison_result
            native_handback = load(
                fixture.reference.root / f"evidence/generation-{fixture.cycles.epoch}-java.json"
            )
            assert native_handback["state"] == "java-ready"
            report["handback"] = {"state": "legacy_active", "native_generation": native_handback}
            report["unresolved_participants"] = fixture.reference.rows(
                "postgres", "SELECT gid,database FROM pg_prepared_xacts"
            )
            assert not report["unresolved_participants"]
        except BaseException as error:
            report.update(
                state="failed",
                failure_type=type(error).__name__,
                finished_at=datetime.now(UTC).isoformat(),
            )
            write_json(root / "failure.json", report)
            write_json(output, report)
            raise
        report.update(state="passed", finished_at=datetime.now(UTC).isoformat())
        write_json(root / "case.json", report)
        if output != root / "case.json":
            write_json(output, report)
        print("Measured native SDK evidence:", output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--clients", required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
