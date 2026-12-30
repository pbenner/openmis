"""Aggregate retained evidence without turning missing gates into release success."""

import argparse
import json
import re
from datetime import UTC, datetime
from pathlib import Path

from acceptance_checks import configuration, exact_checks, performance, require, sha, usability
from native_fixture import digest


def read(path):
    require(
        path.is_file() and not path.is_symlink() and path.stat().st_size <= 64 * 1024**2,
        "Missing or invalid bounded evidence file",
    )

    def pairs(items):
        value = {}
        for key, item in items:
            require(key not in value, "Duplicate evidence key")
            value[key] = item
        return value

    return json.loads(
        path.read_text(),
        object_pairs_hook=pairs,
        parse_constant=lambda _: require(False, "Nonfinite evidence value"),
    )


def resolve(root, name):
    require(isinstance(name, str) and bool(name), "Explicit evidence path required")
    path = Path(name)
    path = path if path.is_absolute() else root / path
    require(path.resolve().is_relative_to(root.resolve()), "Evidence escapes selected workspace")
    return path


def bound(root, row):
    name = next((row[k] for k in ("path", "report", "log") if k in row), None)
    path = resolve(root, name)
    require(
        path.is_file() and digest(path) == sha(row.get("sha256")),
        "Evidence digest differs or file missing",
    )
    return path


def references(root, value):
    count = 0
    if isinstance(value, dict):
        if "manifest" in value and "receipt" in value and "sha256" in value:
            manifest = bound(root, {"path": value["manifest"], "sha256": value["sha256"]})
            require(read(manifest) == value["receipt"], "Embedded package receipt differs")
            package = value["receipt"]["package"]
            bound(
                root, {"path": str(manifest.parent / package["file"]), "sha256": package["sha256"]}
            )
            # Asset paths inside a verified package manifest are archive-relative,
            # not workspace files. The immutable archive binds those retained bytes.
            return 2 + references(root, {k: v for k, v in value.items() if k != "receipt"})
        if "sha256" in value and any(k in value for k in ("path", "report", "log")):
            bound(root, value)
            count += 1
        evidence = value.get("evidence")
        if isinstance(evidence, dict):
            for name, checksum in evidence.items():
                if isinstance(checksum, str) and re.fullmatch(r"[0-9a-f]{64}", checksum):
                    bound(root, {"path": name, "sha256": checksum})
                    count += 1
        for item in value.values():
            count += references(root, item)
    elif isinstance(value, list):
        count += sum(references(root, item) for item in value)
    return count


def combine(states):
    states = list(states)
    require(
        bool(states) and set(states) <= {"passed", "failed", "unrun"}, "Invalid acceptance states"
    )
    return "failed" if "failed" in states else "unrun" if "unrun" in states else "passed"


def registry(root):
    value = read(root / "tests/acceptance/coverage.json")
    require(value.get("format") == "openmis.acceptance-coverage/1", "Coverage format differs")
    spec = (root / "specs/001-openmis-foundation/spec.md").read_text()
    expected = set(re.findall(r"\b(?:FR|NFR|SC)-\d{3}\b", spec))
    for prefix, contract in (
        ("C", "compatibility"),
        ("G", "schema-governance"),
        ("Q", "configuration"),
    ):
        text = (root / f"specs/001-openmis-foundation/contracts/{contract}.md").read_text()
        expected.update(re.findall(rf"\b{prefix}\d{{2}}\b", text))
    require(set(value["requirements"]) == expected, "Normative requirement coverage differs")
    require(
        set(value["required_clients"])
        == {"python_sync", "python_async", "rust_async", "rust_blocking"},
        "Four SDK surfaces required",
    )
    for item in value["requirements"].values():
        require(
            bool(item["gates"]) and set(item["gates"]) <= set(value["gates"]),
            "Requirement has missing gate owners",
        )
    return value


def cases(root, rows, minimum):
    if isinstance(rows, dict):
        rows = list(rows.values())
    require(isinstance(rows, list) and len(rows) >= minimum, "Required native cases missing")
    paths = [bound(root, row) for row in rows]
    require(len(paths) == len(set(paths)), "Duplicate native case evidence")
    for path in paths:
        value = read(path)
        passed = value.get("state") == "passed"
        if value.get("format") == "openmis.native-compatibility-evidence/1":
            passed = value.get("case_passed") is True
        require(passed, "Underlying native case did not pass")
    return len(paths)


def measured_load(root, value):
    result = performance(value)
    from load_configuration import validate_plan

    policy = read(root / "fixtures/manifests/load-profiles.json")
    for name, reference in value["cases"].items():
        path = bound(root, reference)
        observed = read(path)
        plan = observed["plan"]
        validate_plan(plan, policy)
        profile = "baseline" if name.startswith("baseline") else "scaled"
        require(
            plan["profile"] == profile
            and plan["cache_state"] == ("cold" if name.endswith("cold") else "warm"),
            "Measured workload case differs",
        )
        require(
            plan["terminate_replica_at_measurement_second"]
            == (600 if name.endswith("loss") else None),
            "Replica-loss plan differs",
        )
        require(
            observed.get("format") == "openmis.load-measurement/1"
            and observed.get("state") == "passed"
            and observed.get("measurement_window_completed") is True,
            "Full workload measurement missing",
        )
        measurement = observed["measurement"]
        require(
            measurement["measurement_window_seconds"] == 1200
            and measurement["active_sessions"] == plan["sessions"]
            and measurement["latency_targets_passed"] is True,
            "Load timing/session/latency target failed",
        )
        if profile == "scaled":
            require(measurement["offered"] == 120000, "Scaled offered load differs")
        if name.endswith("loss"):
            loss = measurement.get("replica_loss") or {}
            require(
                600 <= loss.get("measurement_offset_seconds", -1) <= 601
                and observed.get("live_apis") == 3,
                "Actual halfway replica loss missing",
            )
        effects = observed["effects"]
        require(
            effects["state"] == "passed"
            and effects["acknowledged_effects"] > 0
            and effects["lost_acknowledged_effects"] == effects["duplicate_effects"] == 0,
            "Load durable effects failed",
        )
        evidence = observed.get("evidence", {})
        require(bool(evidence), "Raw load observations missing")
        base = path.with_name(path.name + ".evidence")
        for name, checksum in evidence.items():
            require(Path(name).name == name, "Invalid load evidence name")
            bound(root, {"path": str(base / name), "sha256": checksum})
        require(
            observed["resource_measurements"]["state"] == "measured"
            and observed["resource_measurements"]["errors"] == 0,
            "Load observations missing",
        )
    return result


def final_validation(root, value):
    required = {
        "format",
        "clippy",
        "rust_tests",
        "ruff",
        "typing",
        "python_tests",
        "architecture",
        "contracts",
        "native_roundtrips",
        "browser_matrix",
        "desktop_matrix",
        "installed_sdk_matrix",
        "production_write_assembly",
        "documentation",
    }
    exact_checks(value.get("checks"), required)
    checked_reports(root, value["checks"])
    commands = value.get("quickstart_commands")
    require(
        isinstance(commands, list) and bool(commands), "Clean quickstart command inventory missing"
    )
    require(
        all(
            row.get("exit_code") == 0
            and row.get("state") == "passed"
            and row.get("command")
            and row.get("sha256")
            for row in commands
        ),
        "Quickstart command did not pass",
    )
    require(
        value.get("clean_setup") is True
        and value.get("all_applicable_quickstart_commands_accounted") is True,
        "Clean setup inventory incomplete",
    )
    expected = {}
    for base in ("crates", "python/openmis"):
        for path in (root / base).rglob("*"):
            if (
                path.is_file()
                and path.suffix in {".rs", ".py", ".toml", ".json", ".sql", ".css", ".html"}
                and not any(p in {"target", "__pycache__"} for p in path.parts)
            ):
                expected[str(path.relative_to(root))] = digest(path)
    for name in (
        "Cargo.toml",
        "Cargo.lock",
        "pyproject.toml",
        "uv.lock",
        "specs/001-openmis-foundation/contracts/openapi.json",
    ):
        expected[name] = digest(root / name)
    require(
        value.get("source_files") == expected, "Final checks do not bind current product sources"
    )
    require(
        value.get("candidate") == "openbis-7.0.0-openmis-null-array-history-1",
        "Final target differs",
    )
    for field in (
        "upstream_release_sha256",
        "patch_manifest_sha256",
        "effective_server_sha256",
        "runtime_manifest_sha256",
        "schema_manifest_sha256",
        "storage_manifest_sha256",
        "adapter_sha256",
    ):
        sha(value.get(field))
    patch_path = root / "fixtures/manifests/openbis-7.0.0-null-array-history.json"
    patch = read(patch_path)
    require(
        value["upstream_release_sha256"] == patch["release_bundle_sha256"]
        and value["patch_manifest_sha256"] == digest(patch_path)
        and value["effective_server_sha256"] == patch["patched_server_sha256"]
        and value["runtime_manifest_sha256"]
        == digest(root / "fixtures/manifests/openbis-7.0.0-runtime.json"),
        "Final validation uses different native reference artifacts",
    )
    return {
        "current_source_files": len(expected),
        "required_checks": len(required),
        "quickstart_commands": len(commands),
    }


def checked_reports(root, rows):
    for row in rows:
        observed = read(bound(root, row))
        require(
            observed.get("id") == row["id"] and observed.get("state") == "passed",
            "Underlying final check did not pass",
        )


def gate(root, definition):
    path = resolve(root, definition["path"])
    if not path.exists() and not path.is_symlink():
        return {"state": "unrun", "path": definition["path"], "reason": "required_evidence_missing"}
    result = {"state": "failed", "path": definition["path"]}
    try:
        value, kind = read(path), definition["validator"]
        require(isinstance(value, dict), "Acceptance gate must be an object")
        result["sha256"] = digest(path)
        if value.get("state") == "unrun":
            return {**result, "state": "unrun", "reason": "explicitly_unrun"}
        require(references(root, value) > 0, "No retained hashed underlying evidence")
        if kind == "us1":
            require(
                value.get("status") == "complete"
                and value.get("core_record_qualified") is True
                and value.get("public_story_tests_passed") is True,
                "Core native acceptance incomplete",
            )
            result["cases"] = cases(root, value.get("case_artifacts"), 30)
        elif kind == "us2":
            require(
                value.get("status") == "complete"
                and value.get("public_story_tests_passed") is True,
                "Governance acceptance incomplete",
            )
            require(
                set(value["governance_coverage"]) == {f"G{i:02}" for i in range(1, 15)},
                "Governance coverage incomplete",
            )
            result["cases"] = cases(root, value.get("cases"), 9)
        elif kind == "us3":
            result["cases"] = cases(root, value.get("cases"), 3)
        else:
            require(value.get("state") == "passed", "Required gate did not pass")
            if kind == "foundation":
                require(
                    value.get("task") == "T032"
                    and value.get("full_repository_check") == "passed"
                    and value.get("measured_scenarios") == 21,
                    "Foundation observations incomplete",
                )
                rows = value.get("cases", [])
                require(
                    len(rows) == 21 and len({row["case"] for row in rows}) == 21,
                    "Foundation fault inventory incomplete",
                )
                for row in rows:
                    observed = read(bound(root, row))
                    require(
                        observed.get("format") == "openmis.recovery-evidence/1"
                        and observed.get("case") == row["case"]
                        and observed.get("native_schema_unchanged") is True,
                        "Foundation fault observation differs",
                    )
            elif kind in {"us4", "us5"}:
                result["cases"] = cases(root, value.get("cases"), 35 if kind == "us4" else 34)
            elif kind == "us6":
                require(
                    value.get("environment_count") == 14 and len(value.get("suites", [])) == 14,
                    "Full graphical environment matrix missing",
                )
            elif kind == "sdk":
                require(
                    value.get("task") == "T139"
                    and set(value.get("clients", {}))
                    == {"python-sync", "python-async", "rust-async", "rust-blocking"},
                    "Four-client SDK acceptance missing",
                )
                for observed in value["clients"].values():
                    require(
                        observed.get("successful_operations") == 96
                        and observed.get("operations_with_typed_negative_responses") == 96,
                        "SDK measured operation coverage incomplete",
                    )
            elif kind == "us7":
                graphical = value.get("graphical", {})
                require(
                    value.get("task") == "T141"
                    and graphical.get("environment_count") == 14
                    and graphical.get("measured_case_count") == 42
                    and len(graphical.get("cases", [])) == 42,
                    "Combined final-story graphical matrix incomplete",
                )
            elif kind == "replicas":
                require(
                    value.get("api_instances") == 4
                    and value.get("acknowledged_effects", 0) > 0
                    and value.get("lost_acknowledged_effects")
                    == value.get("duplicate_effects")
                    == 0,
                    "Replica durability checks failed",
                )
            elif kind == "performance":
                result["observations"] = measured_load(root, value)
            elif kind == "usability":
                observations = dict(value)
                for field in ("participants", "stewards"):
                    observations[field] = [read(bound(root, row)) for row in value[field]]
                result["observations"] = usability(observations)
            elif kind == "configuration":
                checked_reports(root, value["checks"])
                result["observations"] = configuration(value)
            elif kind == "accessibility":
                exact_checks(value.get("checks"), {"SC-007", "SC-011"})
                checked_reports(root, value["checks"])
                require(
                    value.get("human_findings_resolved") is True
                    and value.get("all_core_routes_reviewed") is True,
                    "Final accessibility review incomplete",
                )
                require(
                    gate(
                        root,
                        {"path": "artifacts/acceptance/usability.json", "validator": "usability"},
                    )["state"]
                    == "passed",
                    "Observed usability gate missing",
                )
            elif kind == "final_validation":
                result["observations"] = final_validation(root, value)
            else:
                raise ValueError("Unknown evidence validator")
        result["state"] = "passed"
    except (ValueError, KeyError, TypeError, OSError, AssertionError) as error:
        result["failure_type"] = type(error).__name__
        result["reason"] = (
            str(error) if isinstance(error, ValueError) else "invalid_or_incomplete_evidence"
        )
    return result


def operations(root, coverage):
    from update_operation_coverage import update

    rows = read(root / coverage["operation_coverage"])["operations"]
    reports = {m["report"] for row in rows for m in row.get("measurements", {}).values()}
    require(len(reports) == 1, "One complete four-client conformance observation required")
    update(root, resolve(root, next(iter(reports))), check=True)
    result = []
    for row in rows:
        require(
            set(row["measurements"]) == set(coverage["required_clients"]),
            "Operation client coverage incomplete",
        )
        for client, measurement in row["measurements"].items():
            bound(root, measurement)
            result.append(
                {
                    "operation": row["operation"]["operation_id"],
                    "client": client,
                    "state": "passed",
                    **measurement,
                }
            )
    return result


def unmeasured_operations(root, coverage, state):
    api = read(root / "specs/001-openmis-foundation/contracts/openapi.json")
    names = {
        operation["operationId"]
        for path in api["paths"].values()
        for operation in path.values()
        if isinstance(operation, dict) and "operationId" in operation
    }
    return [
        {"operation": name, "client": client, "state": state}
        for name in sorted(names)
        for client in coverage["required_clients"]
    ]


def collect(root):
    coverage = registry(root)
    gates = {key: gate(root, value) for key, value in coverage["gates"].items()}
    try:
        measured = operations(root, coverage)
        operation_state = "passed"
    except (ValueError, KeyError, OSError, AssertionError, TypeError) as error:
        inventory = root / coverage["operation_coverage"]
        missing = not inventory.is_file()
        if not missing:
            try:
                rows = read(inventory)["operations"]
                missing = any(
                    not resolve(root, item["report"]).is_file()
                    for row in rows
                    for item in row.get("measurements", {}).values()
                )
            except (ValueError, KeyError, TypeError):
                pass
        operation_state = "unrun" if missing else "failed"
        measured = unmeasured_operations(root, coverage, operation_state)
        gates["operation_clients"] = {
            "state": operation_state,
            "failure_type": type(error).__name__,
        }
    requirements = {
        key: {**value, "state": combine(gates[g]["state"] for g in value["gates"])}
        for key, value in coverage["requirements"].items()
    }
    state = combine(
        [
            operation_state,
            *(g["state"] for g in gates.values()),
            *(r["state"] for r in requirements.values()),
        ]
    )
    return {
        "format": "openmis.acceptance-report/1",
        "recorded_at": datetime.now(UTC).isoformat(),
        "candidate": coverage["candidate"],
        "state": state,
        "complete": state == "passed",
        "compatibility_certified": state == "passed",
        "coverage_sha256": digest(root / "tests/acceptance/coverage.json"),
        "assembler": {
            name: digest(root / name)
            for name in (
                "tools/acceptance_evidence.py",
                "tools/acceptance_checks.py",
                "tools/xtask/src/acceptance.rs",
                "tools/update_operation_coverage.py",
                "tools/collect_sdk_evidence.py",
                "tools/sdk_coverage.py",
            )
        },
        "gates": gates,
        "requirements": requirements,
        "operation_clients": measured,
        "limitations": [
            "Historical story evidence remains scoped to its recorded build; final validation must bind the current product sources.",
            "A missing participant session, reference deployment, native fixture or final matrix prevents a complete report.",
            "This command does not publish a supported profile or modify task/checklist status.",
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--require-complete", action="store_true")
    args = parser.parse_args()
    require(
        args.root.is_absolute() and args.output.is_absolute() and not args.output.exists(),
        "Explicit workspace and fresh absolute report required",
    )
    report = collect(args.root)
    with args.output.open("x") as output:
        json.dump(report, output, indent=2)
        output.write("\n")
    print("Acceptance report: " + str(args.output) + " (" + report["state"] + ")")
    return 0 if report["complete"] or not args.require_complete else 1


if __name__ == "__main__":
    raise SystemExit(main())
