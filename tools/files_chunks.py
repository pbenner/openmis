"""Durable chunk progress, real service restart and verified native publication."""

import copy
import hashlib
import uuid
from pathlib import Path

from files_data import prepare
from files_http import CHUNK_BYTES
from governance_http import segment
from native_fixture import digest


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def chunks(client, transfer):
    return client.get("/transfers/" + segment(transfer["id"]) + "/chunks?limit=100")["items"]


def final_error(fixture, client, transfer, checksums, *, revision=None):
    status, value = client.request(
        "POST",
        "/transfers/" + segment(transfer["id"]) + "/finalize",
        {"manifest_revision": revision or transfer["revision"], "file_checksums": checksums},
        transfer["revision"],
    )
    http_status = status
    if status == 202:
        result = fixture.dispatch(value["id"])
        assert result["dispatch_status"] in {"rejected", "completed"}, result
        value = client.get("/operations/" + segment(value["id"]))
        assert value["state"] in {"failed", "rejected"}, value
        status = value["error"]["status"]
    assert 400 <= status < 500, (status, value)
    current = client.get("/transfers/" + segment(transfer["id"]))
    assert current["published_resources"] == []
    return {
        "status": status,
        "submission_http_status": http_status,
        "failure": value,
        "published_resources": current["published_resources"],
    }


def run(fixture, client, _size):
    data = prepare(fixture, client)
    contents = {
        "large ü.bin": b"A" * CHUNK_BYTES + b"end",
        "small.bin": b"small\x00\xff",
        "empty": b"",
    }
    request = {
        "target": {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": data["owner"]["id"]},
            "parent_id": None,
        },
        "files": [
            {"file_key": str(i), "logical_path": path, "size_bytes": str(len(raw))}
            for i, (path, raw) in enumerate(contents.items())
        ],
    }
    status, created = client.request("POST", "/transfers", request)
    assert status == 202 and created["state"] == "completed", (status, created)
    transfer = created["result"]["value"]
    checksums = [
        {"file_key": f["file_key"], "sha256": sha(contents[f["logical_path"]])}
        for f in transfer["files"]
    ]
    invalid = {}
    attempts = {
        "checksum": (1, b"end", {"sha256": "0" * 64}),
        "short_nonfinal_chunk": (0, b"A", {}),
        "oversized_chunk": (0, b"A", {"Content-Length": str(CHUNK_BYTES + 1)}),
        "wrong_index": (999, b"A", {}),
    }
    for kind, (index, raw, headers) in attempts.items():
        status, _, _ = client.chunk(transfer, index, raw, **headers)
        assert 400 <= status < 500, (kind, status)
        assert chunks(client, transfer) == []
        invalid[kind] = {"status": status, "accepted_bytes": 0}
    for kind, query in {
        "wrong_offset": "file_offset_bytes=1",
        "wrong_file": "file_key=other",
        "wrong_total_length": "total_file_bytes=1",
    }.items():
        status, _, _ = client.raw(
            "PUT",
            "/transfers/" + segment(transfer["id"]) + "/chunks/1?" + query,
            b"end",
            {"Content-Type": "application/octet-stream", "X-Chunk-Sha256": sha(b"end")},
        )
        assert 400 <= status < 500 and chunks(client, transfer) == [], (kind, status)
        invalid[kind] = {
            "status": status,
            "accepted_bytes": 0,
            "immutable_geometry_override_rejected": True,
        }
    first = contents["large ü.bin"][:CHUNK_BYTES]
    status, _, _ = client.chunk(transfer, 0, first)
    assert status == 204
    accepted = chunks(client, transfer)
    status, _, _ = client.chunk(transfer, 0, first)
    assert status == 204 and chunks(client, transfer) == accepted
    staging = Path(fixture.broker_core["files"]["staging_root"])
    copies = sum(digest(p) == sha(first) for p in staging.rglob("*") if p.is_file())
    assert copies == 1
    # The conflicting digest is rejected before pulling a body; the immutable
    # length still describes the original full-size global chunk.
    status, _, _ = client.chunk(
        transfer, 0, b"B", sha256=sha(b"B" * CHUNK_BYTES), **{"Content-Length": str(CHUNK_BYTES)}
    )
    assert status == 409 and chunks(client, transfer) == accepted
    errors = {
        "missing_chunk": final_error(fixture, client, transfer, checksums),
        "missing_file_checksum": final_error(fixture, client, transfer, checksums[:-1]),
        "stale_manifest": final_error(fixture, client, transfer, checksums, revision="stale"),
    }
    fixture.stop()
    fixture.start()
    client.rebind(fixture.ready)
    after_restart = chunks(client, transfer)
    assert after_restart == accepted
    sent = []
    for file in transfer["files"]:
        raw = contents[file["logical_path"]]
        for offset in range(0, len(raw), CHUNK_BYTES):
            index = int(file["first_chunk_index"]) + offset // CHUNK_BYTES
            if any(int(item["index"]) == index for item in accepted):
                continue
            status, _, _ = client.chunk(transfer, index, raw[offset : offset + CHUNK_BYTES])
            assert status == 204
            sent.append(index)
    assert 0 not in sent
    wrong = copy.deepcopy(checksums)
    wrong[0]["sha256"] = "0" * 64
    errors["whole_file_checksum"] = final_error(fixture, client, transfer, wrong)
    key = str(uuid.uuid4())
    receipt = client.finalize(fixture, transfer, checksums, key=key)
    replay = client.finalize(fixture, transfer, checksums, key=key)
    assert replay == receipt
    final = client.get("/transfers/" + segment(transfer["id"]))
    assert final["state"] == "committed"
    downloaded = {}
    for resource in final["published_resources"]:
        path = "/entity-files/" + segment(resource["id"])
        entry = client.get(path)
        status, _, raw = client.raw("GET", path + "/content?version=" + segment(entry["version"]))
        assert status == 200 and raw == contents[entry["name"]]
        downloaded[entry["name"]] = sha(raw)
    publications = fixture.reference.rows(
        "openbis_prod",
        "SELECT count(*) AS n FROM data_all WHERE code='"
        + data["owner"]["id"].replace("'", "''")
        + "'",
    )[0]["n"]
    assert publications == 1
    return {
        "first_chunk": {"status": 204},
        "identical_retry": {"status": 204, "stored_copies": copies},
        "conflicting_retry": {
            "status": 409,
            "original_bytes_preserved": downloaded["large ü.bin"] == sha(contents["large ü.bin"]),
        },
        "invalid": invalid,
        "before_restart": {"accepted_ranges": accepted},
        "after_restart": {"accepted_ranges": after_restart},
        "resume": {
            "already_accepted_chunks_resent": sum(i == 0 for i in sent),
            "sent_indices": sent,
        },
        "finalize_errors": errors,
        "finalize": {"state": receipt["state"], "operation_id": receipt["id"]},
        "finalize_retry": {"operation_id": replay["id"]},
        "native_publications": publications,
        "downloaded_file_sha256": downloaded,
        "source_file_sha256": {k: sha(v) for k, v in contents.items()},
        "empty_file": next(f for f in final["files"] if f["logical_path"] == "empty"),
    }
