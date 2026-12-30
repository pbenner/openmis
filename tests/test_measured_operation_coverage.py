"""Measured references must resolve to actual successes and preserved typed Problems."""

import copy
import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def measured(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("update_operation_coverage")
    path = tmp_path / "artifacts/conformance.json"
    path.parent.mkdir()
    path.write_text("{}")
    api = tmp_path / "specs/001-openmis-foundation/contracts/openapi.json"
    api.parent.mkdir(parents=True)
    api.write_text(
        json.dumps(
            {
                "paths": {
                    "/example": {
                        "get": {
                            "operationId": "example",
                            "responses": {"200": {}, "206": {}, "default": {}},
                        }
                    }
                }
            }
        )
    )
    calls = [
        {
            "operation": "example",
            "outcome": outcome,
            "status": status,
            "public_response": {
                "status": status,
                "response_complete": True,
                "problem_digest": "problem" if status == 403 else None,
            },
            "typed_problem_preserved": status == 403,
        }
        for status, outcome in ((200, "success"), (206, "success"), (403, "problem"))
    ]
    operation = {
        "success": {"passed": True, "calls": [0, 1]},
        "negative_responses": [
            {"passed": True, "call": 2, "status": 403, "typed_problem_preserved": True}
        ],
        "uncovered_declared_responses": [],
    }
    value = {
        "clients": {
            surface: {"operations": {"example": copy.deepcopy(operation)}}
            for surface in module.SURFACES
        },
        "calls": {surface: copy.deepcopy(calls) for surface in module.SURFACES},
    }
    # This unit fixture tests evidence indexing; it deliberately does not claim native acceptance.
    monkeypatch.setattr(module, "report", lambda *_: value)
    return module, tmp_path, path, value


def test_measured_calls_bind_each_surface_to_exact_report_bytes(measured):
    module, root, path, _ = measured
    result = module.measurements(root, path)["example"]
    assert len(result) == 4
    assert all(
        value
        == {
            "report": "artifacts/conformance.json",
            "sha256": module.digest(path),
            "success_calls": [0, 1],
            "negative_calls": [2],
        }
        for value in result.values()
    )


@pytest.mark.parametrize(
    "corruption",
    [
        "wrong_operation",
        "incomplete_response",
        "untyped_problem",
        "false_status",
        "missing_status",
        "invalid_index",
        "duplicate_index",
        "success_as_negative",
    ],
)
def test_changed_missing_or_misclassified_calls_cannot_qualify(measured, corruption):
    module, root, path, value = measured
    calls = value["calls"]["rust-async"]
    operation = value["clients"]["rust-async"]["operations"]["example"]
    if corruption == "wrong_operation":
        calls[0]["operation"] = "different"
    elif corruption == "incomplete_response":
        calls[0]["public_response"]["response_complete"] = False
    elif corruption == "untyped_problem":
        calls[2]["typed_problem_preserved"] = False
    elif corruption == "false_status":
        calls[2]["public_response"]["status"] = 200
    elif corruption == "missing_status":
        operation["success"]["calls"] = [0]
    elif corruption == "invalid_index":
        operation["success"]["calls"] = [-1]
    elif corruption == "duplicate_index":
        operation["success"]["calls"] = [0, 0, 1]
    else:
        operation["negative_responses"][0]["call"] = 0
    with pytest.raises(AssertionError):
        module.measurements(root, path)
