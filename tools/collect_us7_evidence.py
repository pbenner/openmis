"""Collect measured US7 evidence; absent or changed artifacts prevent acceptance."""

import argparse
import re
from datetime import UTC, datetime
from pathlib import Path

from compatibility_scenarios import load
from native_fixture import digest, write_json
from update_operation_coverage import update
from us7_graphical_evidence import graphical
from us7_native_evidence import administration, retained_acceptance, sdk_inputs


def collect(args):
    if args.output.exists():
        raise ValueError("Select a fresh US7 acceptance output")
    sdk = retained_acceptance(args.sdk_acceptance, "T139")
    replicas = retained_acceptance(args.replica_acceptance, "T140")
    first, second = administration(args.roundtrip, args.permissions)
    assert first["client_builds"] == sdk["client_builds"]
    assert first["executable_sha256"] == digest(args.executable)
    assert str(args.conformance) in sdk["evidence"]
    sdk_inputs(args.root, args.packages, sdk["client_builds"])
    update(args.root, args.conformance, check=True)
    matrix = graphical(
        args.root, args.graphical, (args.deb, args.appimage), args.ui, args.executable
    )
    regression = load(args.browser_regression)
    assert regression["state"] == "passed" and regression["case"] == "schema-review"
    assert (
        regression["source_stable"] is True and regression["source_files_changed_during_run"] == []
    )
    assert regression["source_files"]["ui_actions.py"] == digest(args.root / "tools/ui_actions.py")
    assert regression["observations"]["G06"]["passed"] is True
    assert regression["client"]["kind"] == "browser" and regression["client"]["page_errors"] == []
    assert not regression.get("failure_type") and not regression.get("handover_failure_type")
    test = args.native_test.read_text()
    for name in (
        "access_changes_reach_existing_sessions_and_cannot_escalate_privileges",
        "identities_groups_memberships_and_grants_roundtrip_with_native_history",
    ):
        assert "test " + name + " ... ok" in test
    assert "test result: ok. 2 passed; 0 failed" in test
    check = args.required_check.read_text()
    assert "make: ***" not in check and "test result: FAILED" not in check
    assert "cargo fmt --all -- --check" in check
    assert "cargo clippy --locked --workspace --all-targets --all-features" in check
    assert "Architecture checks passed" in check and "Success: no issues found" in check
    assert "Doc-tests openmis_desktop" in check
    python = re.findall(r"(\d+) passed, (\d+) deselected", check)
    assert len(python) == 1
    paths = [
        args.sdk_acceptance,
        args.replica_acceptance,
        args.conformance,
        args.roundtrip,
        args.permissions,
        args.native_test,
        args.graphical,
        args.deb,
        args.appimage,
        args.required_check,
        args.browser_regression,
        args.root / "tests/contracts/operation-coverage.json",
    ]
    result = {
        "format": "openmis.story-acceptance/1",
        "story": "US7",
        "task": "T141",
        "state": "passed",
        "recorded_at": datetime.now(UTC).isoformat(),
        "fixture_only": True,
        "compatibility_certified": False,
        "sdk": {
            "clients": sdk["clients"],
            "client_builds": sdk["client_builds"],
            "retained_task": "T139",
            "current_source_equals_qualified_archives": True,
        },
        "administration": {
            "operations": sorted(first["operations"]),
            "native_followup_edit": first["native_followup_edit"],
            "denied_cases": sorted(second["denied"]),
            "existing_sessions": 2,
            "api_processes": 2,
            "duplicate_effects": 0,
            "authentication_scope": second["authentication_scope"],
        },
        "replicas": {
            "retained_task": "T140",
            "api_instances": replicas["api_instances"],
            "acknowledged_effects": replicas["acknowledged_effects"],
            "lost_acknowledged_effects": replicas["lost_acknowledged_effects"],
            "duplicate_effects": replicas["duplicate_effects"],
        },
        "graphical": matrix,
        "required_check": {
            "rust_passed": sum(map(int, re.findall(r"test result: ok\. (\d+) passed", check))),
            "python_passed": int(python[0][0]),
            "python_external_deselected": int(python[0][1]),
        },
        "evidence": {str(p.relative_to(args.root)): digest(p) for p in paths},
        "assembler": {
            p.name: digest(p)
            for p in (
                Path(__file__),
                Path(__file__).with_name("us7_native_evidence.py"),
                Path(__file__).with_name("us7_graphical_evidence.py"),
                Path(__file__).with_name("update_operation_coverage.py"),
                Path(__file__).with_name("us7_scenario_sources.py"),
                Path(__file__).with_name("collect_us7_graphical_matrix.py"),
            )
        },
        "limitations": [
            "Native administration comparisons use the installed Rust async surface; complete four-surface operation conformance is retained from the verified identical T139 packages and drivers.",
            "Graphical cases execute a frozen copy of scenario sources; each report retains their exact bytes and SHA-256 values.",
            "Controlled fixture sessions and source decisions are not institutional credential authentication or real maintainer approvals.",
            "Only native-supported attribution is asserted: group deletion has a native event, creation has registerer fields, and every write has a durable operation principal.",
            "Four-replica process-loss recovery is retained from T140; production mutation deployment, load, human evaluation and final compatibility remain separate gates.",
            "The standard production entrypoint currently exposes read-only services and an idle mutation dispatcher.",
        ],
    }
    write_json(args.output, result)
    print("Measured US7 acceptance:", args.output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    for name in (
        "sdk-acceptance",
        "replica-acceptance",
        "conformance",
        "roundtrip",
        "permissions",
        "native-test",
        "graphical",
        "deb",
        "appimage",
        "ui",
        "executable",
        "packages",
        "required-check",
        "browser-regression",
        "output",
    ):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    for key in vars(args):
        setattr(args, key, getattr(args, key).absolute())
    collect(args)
