"""Collect measured T139 reports; missing native/client gates prevent completion."""

import argparse
import re
from pathlib import Path

from compatibility_scenarios import load
from native_fixture import digest, write_json
from sdk_coverage import operations

SURFACES = {"rust-async", "rust-blocking", "python-sync", "python-async"}
BOUNDARIES = {
    "installed_without_checkout",
    "unrelated_working_directory",
    "spaces_and_unicode",
    "read_only_package",
    "two_client_endpoint_isolation",
    "timeout_does_not_cancel",
    "retry_keeps_intent_and_key",
    "pruned_result_does_not_resubmit",
    "unknown_required_variant_rejected",
    "precise_values",
    "null_absence_empty",
    "query_bound_pagination",
    "streamed_ranges",
}


def report(path, case):
    value = load(path)
    assert value["format"] == "openmis.automation-evidence/1" and value["state"] == "passed"
    assert value["case"] == case and value["fixture_only"] is True
    assert value["compatibility_certified"] is False
    assert set(value["clients"]) == SURFACES
    assert value["reference"]["patch_id"] == "openbis-7.0.0-openmis-null-array-history-1"
    assert value["before"]["schema"] == value["after"]["schema"]
    assert set(value["before"]["schema"]) == {"openbis_prod", "messages_prod", "pathinfo_prod"}
    assert all(re.fullmatch(r"[a-f0-9]{64}", sha) for sha in value["before"]["schema"].values())
    assert value["unresolved_participants"] == [] and value["handback"]["state"] == "legacy_active"
    assert value["native_readback"] and value["source_files"] and value["requests"]
    for result in value["clients"].values():
        assert result["native_record"] and result["native_afs"]
    return value


def collect(args):
    if args.output.exists():
        raise ValueError("Select a fresh SDK acceptance output")
    api = load(args.root / "specs/001-openmis-foundation/contracts/openapi.json")
    names = set(operations(api))
    assert len(names) == 96
    conformance = report(args.conformance, "sdk-operation-conformance")
    boundaries = report(args.boundaries, "sdk-client-boundaries")
    assert conformance["client_builds"] == boundaries["client_builds"]
    assert conformance["native_definition_readback"]
    results = {}
    for surface in sorted(SURFACES):
        client = conformance["clients"][surface]
        coverage = client["operations"]
        assert set(coverage) == names
        for name, operation in coverage.items():
            assert operation["success"]["passed"] is True, (surface, name)
            assert operation["uncovered_declared_responses"] == [], (surface, name)
            assert operation["negative_responses"], (surface, name)
            assert all(
                p["passed"] is True and p["typed_problem_preserved"] is True
                for p in operation["negative_responses"]
            )
        assert set(client["governance"]) == {f"G{i:02}" for i in range(1, 15)}
        assert client["governance"]["G06"]["state"] == "completed"
        assert client["governance"]["G14"]["operation_state"] == "failed"
        assert client["native_dss"]
        checks = boundaries["clients"][surface]
        assert all(checks[name]["passed"] is True for name in BOUNDARIES)
        assert checks["undocumented_environment_reads"] == []
        results[surface] = {
            "successful_operations": len(coverage),
            "operations_with_typed_negative_responses": len(coverage),
            "governance_cases": sorted(client["governance"]),
            "boundary_checks": sorted(BOUNDARIES),
        }
    log = args.required_check.read_text()
    assert "make: ***" not in log and "test result: FAILED" not in log
    assert (
        "cargo fmt --all -- --check" in log
        and "cargo clippy --locked --workspace --all-targets --all-features" in log
    )
    assert "Architecture checks passed" in log and "Success: no issues found" in log
    assert "Doc-tests openmis_desktop" in log
    rust = sum(map(int, re.findall(r"test result: ok\. (\d+) passed", log)))
    python = re.findall(r"(\d+) passed, (\d+) deselected", log)
    assert rust and len(python) == 1
    for path, name in (
        (
            args.conformance_test,
            "installed_clients_have_catalog_wide_success_and_declared_negative_coverage",
        ),
        (
            args.boundaries_test,
            "installed_clients_are_relocatable_and_preserve_timeout_and_replay_semantics",
        ),
    ):
        text = path.read_text()
        assert re.search(r"test result: ok\. [12] passed; 0 failed", text)
        assert re.search(r"test " + re.escape(name) + r" \.\.\. ok", text)
    paths = (
        args.conformance,
        args.boundaries,
        args.required_check,
        args.conformance_test,
        args.boundaries_test,
    )
    result = {
        "task": "T139",
        "state": "passed",
        "fixture_only": True,
        "compatibility_certified": False,
        "clients": results,
        "client_builds": conformance["client_builds"],
        "evidence": {str(p): digest(p) for p in paths},
        "required_check": {
            "rust_passed": rust,
            "python_passed": int(python[0][0]),
            "python_external_deselected": int(python[0][1]),
        },
        "limitations": [
            "Controlled fixture source decisions and isolated OIDC peer are not actual maintainer or institutional authentication approvals.",
            "Container archive is the observed native no-op; no physical archive backend is qualified.",
            "Unknown required response variants use an explicit relay protocol fault.",
            "Read-only and checkout-hidden package evidence is referenced from qualification of the identical archives.",
            "Multi-replica recovery, complete graphical parity, performance, human evaluation and production support remain separate gates.",
        ],
    }
    write_json(args.output, result)
    print("Measured SDK acceptance:", args.output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    for name in (
        "conformance",
        "boundaries",
        "required-check",
        "conformance-test",
        "boundaries-test",
        "output",
    ):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    for key in vars(args):
        setattr(args, key, getattr(args, key).absolute())
    collect(args)
