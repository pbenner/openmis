"""Immutable manifest acceptance through native admission and real control state."""

import copy
import uuid
from pathlib import Path

from files_data import prepare
from files_http import CHUNK_BYTES
from governance_http import segment


def staged_files(fixture):
    root = Path(fixture.broker_core["files"]["staging_root"])
    return {str(p.relative_to(root)): p.stat().st_size for p in root.rglob("*") if p.is_file()}


def run(fixture, client, _size):
    data = prepare(fixture, client)
    request = {
        "target": data["target"],
        "files": [
            {"file_key": "empty", "logical_path": "empty.txt", "size_bytes": "0"},
            {
                "file_key": "large",
                "logical_path": "Größe/測定.bin",
                "size_bytes": str(CHUNK_BYTES + 3),
            },
            {"file_key": "small", "logical_path": "small.bin", "size_bytes": "2"},
        ],
    }
    key = str(uuid.uuid4())
    status, initial = client.request("POST", "/transfers", request, key=key)
    assert status == 202 and initial["state"] == "completed", (status, initial)
    transfer = initial["result"]["value"]
    status, replay = client.request("POST", "/transfers", request, key=key)
    assert status == 202 and replay == initial, (status, replay)
    changes = {}
    for kind in ("target", "file_order", "file_key", "logical_path", "size", "process_context"):
        changed = copy.deepcopy(request)
        if kind == "target":
            changed["target"] = {
                "kind": "entity_files",
                "owner": data["target"]["owner"],
                "parent_id": None,
            }
        elif kind == "file_order":
            changed["files"].reverse()
        elif kind == "process_context":
            changed["target"]["process_context"]["node_id"] = "different-node"
        else:
            field, value = {
                "file_key": ("file_key", "different"),
                "logical_path": ("logical_path", "different.txt"),
                "size": ("size_bytes", "1"),
            }[kind]
            changed["files"][0][field] = value
        status, response = client.request("POST", "/transfers", changed, key=key)
        assert status == 409, (kind, status, response)
        changes[kind] = {"status": status, "code": response["code"]}
    invalid = {}
    before = staged_files(fixture)
    for kind in (
        "traversal",
        "absolute_path",
        "duplicate_normalized_path",
        "duplicate_file_key",
        "unsupported_link",
        "too_many_files",
    ):
        changed = copy.deepcopy(request)
        if kind in ("traversal", "absolute_path"):
            changed["files"][0]["logical_path"] = "../escape" if kind == "traversal" else "/escape"
        elif kind == "duplicate_normalized_path":
            changed["files"][1]["logical_path"] = changed["files"][0]["logical_path"]
        elif kind == "duplicate_file_key":
            changed["files"][1]["file_key"] = changed["files"][0]["file_key"]
        elif kind == "unsupported_link":
            changed["files"][0]["link_target"] = "outside"
        else:
            changed["files"] = [
                {"file_key": str(i), "logical_path": str(i), "size_bytes": "0"}
                for i in range(10_001)
            ]
        status, response = client.request("POST", "/transfers", changed)
        assert status == (400 if kind in {"unsupported_link", "too_many_files"} else 422), (
            kind,
            status,
            response,
        )
        assert staged_files(fixture) == before
        invalid[kind] = {"status": status, "code": response["code"], "staging_created": False}
    status, cancelled = client.request(
        "DELETE", "/transfers/" + segment(transfer["id"]), revision=transfer["revision"]
    )
    assert status == 202 and cancelled["state"] == "completed", (status, cancelled)
    final = client.get("/transfers/" + segment(transfer["id"]))
    assert final["state"] == "cancelled" and final["published_resources"] == [], final
    return {
        "transfer": transfer,
        "replayed_transfer": replay["result"]["value"],
        "same_key_changes": changes,
        "invalid": invalid,
        "cancelled": final,
    }
