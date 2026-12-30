"""Bind the operation inventory to actual installed-SDK success and Problem calls."""

import argparse
import json
from pathlib import Path

from collect_sdk_evidence import SURFACES, report
from native_fixture import digest
from sdk_coverage import operations

CLIENT_SOURCES = {
    "rust-async": "crates/sdk/src/operations.rs",
    "rust-blocking": "crates/sdk/src/blocking/operations.rs",
    "python-sync": "python/openmis/src/openmis/client.py",
    "python-async": "python/openmis/src/openmis/async_client.py",
}
CASE = {
    "path": "tests/contracts/sdk_parity.rs",
    "symbol": "installed_clients_have_catalog_wide_success_and_declared_negative_coverage",
}


def measurements(root, path):
    value = report(path, "sdk-operation-conformance")
    api = json.loads((root / "specs/001-openmis-foundation/contracts/openapi.json").read_text())
    catalog = operations(api)
    relative = str(path.relative_to(root))
    assert relative.startswith("artifacts/")
    sha = digest(path)
    result = {name: {} for name in catalog}
    for surface in sorted(SURFACES):
        declared = value["clients"][surface]["operations"]
        assert set(declared) == set(catalog)
        calls = value["calls"][surface]
        for name, operation in catalog.items():
            observed = declared[name]
            assert observed["success"]["passed"] is True
            assert observed["uncovered_declared_responses"] == []
            success = observed["success"]["calls"]
            negatives = observed["negative_responses"]
            negative = [item["call"] for item in negatives]
            assert success and negative and len(set(success)) == len(success)
            assert len(set(negative)) == len(negative) and not set(success) & set(negative)
            for index in success + negative:
                assert type(index) is int and 0 <= index < len(calls)
                call = calls[index]
                assert call["operation"] == name
                response = call["public_response"]
                assert response["status"] == call["status"] and response["response_complete"]
                if index in success:
                    assert call["outcome"] == "success" and 200 <= call["status"] < 300
                else:
                    assert call["outcome"] == "problem" and call["status"] >= 400
                    assert call["typed_problem_preserved"] is True and response["problem_digest"]
            for item in negatives:
                assert item["passed"] is True and item["typed_problem_preserved"] is True
                assert item["status"] == calls[item["call"]]["status"]
            statuses = {str(calls[index]["status"]) for index in success}
            assert {code for code in operation["responses"] if code.startswith("2")} <= statuses
            result[name][surface.replace("-", "_")] = {
                "report": relative,
                "sha256": sha,
                "success_calls": success,
                "negative_calls": negative,
            }
    return result


def update(root, conformance, *, check=False):
    path = root / "tests/contracts/operation-coverage.json"
    value = json.loads(path.read_text())
    measured = measurements(root, conformance)
    assert {row["operation"]["operation_id"] for row in value["operations"]} == set(measured)
    for row in value["operations"]:
        name = row["operation"]["operation_id"]
        clients = {}
        for surface, source in CLIENT_SOURCES.items():
            symbol = ("def " if surface.startswith("python") else "fn ") + name + "("
            assert symbol in (root / source).read_text()
            clients[surface.replace("-", "_")] = {"path": source, "symbol": symbol}
        if check:
            assert row["clients"] == clients and row["measurements"] == measured[name]
            assert all(CASE in row[key] for key in ("positive_cases", "negative_cases"))
        else:
            row.update(clients=clients, measurements=measured[name])
            for key in ("positive_cases", "negative_cases"):
                if CASE not in row[key]:
                    row[key].append(CASE)
    if not check:
        path.write_text(json.dumps(value, indent=2) + "\n")
    print("Measured inventory verified: 96 operations on four installed SDK surfaces")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--conformance", type=Path, required=True)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    update(args.root.absolute(), args.conformance.absolute(), check=args.check)
