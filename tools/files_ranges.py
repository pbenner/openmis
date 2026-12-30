"""Pinned native content, HTTP byte ranges and current principal isolation."""

import hashlib
import json

from files_data import prepare
from files_http import FileClient
from governance_http import segment


def run(fixture, client, _size):
    data = prepare(fixture, client)
    source = bytes(position % 251 for position in range(8192))
    digest = hashlib.sha256(source).hexdigest()
    target = {
        "kind": "entity_files",
        "owner": {"kind": "objects", "id": data["owner"]["id"]},
        "parent_id": None,
    }
    status, created = client.request(
        "POST",
        "/transfers",
        {
            "target": target,
            "files": [
                {"file_key": "raw", "logical_path": "ranges ü.bin", "size_bytes": str(len(source))}
            ],
        },
    )
    assert status == 202 and created["state"] == "completed", (status, created)
    transfer = created["result"]["value"]
    assert client.chunk(transfer, 0, source)[0] == 204
    checksums = [{"file_key": "raw", "sha256": digest}]
    client.finalize(fixture, transfer, checksums)
    final = client.get("/transfers/" + segment(transfer["id"]))
    assert len(final["published_resources"]) == 1
    file_id = final["published_resources"][0]["id"]
    entry = client.get("/entity-files/" + segment(file_id))
    path = "/entity-files/" + segment(file_id) + "/content?version=" + segment(entry["version"])
    ranges = []
    for selected, start, end in [
        ("bytes=0-127", 0, 128),
        ("bytes=300-700", 300, 701),
        ("bytes=8000-", 8000, len(source)),
        ("bytes=-257", len(source) - 257, len(source)),
    ]:
        status, headers, raw = client.raw(
            "GET", path, headers={"Range": selected, "If-Range": '"sha256:' + digest + '"'}
        )
        headers = {k.lower(): v for k, v in headers.items()}
        assert status == 206 and raw == source[start:end]
        assert headers["content-range"] == f"bytes {start}-{end - 1}/{len(source)}"
        assert int(headers["content-length"]) == len(raw)
        ranges.append(
            {
                "status": status,
                "start": start,
                "bytes": list(raw),
                "content_length": int(headers["content-length"]),
            }
        )
    status, _, _ = client.raw("GET", path, headers={"Range": f"bytes={len(source)}-"})
    assert status == 416
    unsatisfiable = {"status": status}
    status, headers, raw = client.raw(
        "GET", path, headers={"Range": "bytes=0-127", "If-Range": '"sha256:' + "0" * 64 + '"'}
    )
    headers = {k.lower(): v for k, v in headers.items()}
    assert status == 200 and raw == source and "content-range" not in headers
    stale = {
        "status": status,
        "range_ignored": True,
        "content_length": len(raw),
        "sha256": hashlib.sha256(raw).hexdigest(),
        "etag": headers["etag"],
    }
    other = FileClient(fixture.ready, "fixture_observer")
    transfer_path = "/transfers/" + segment(transfer["id"])
    denied = {}
    for action, method, selected, body, revision in [
        ("status", "GET", transfer_path, None, None),
        ("list_chunks", "GET", transfer_path + "/chunks", None, None),
        (
            "finalize",
            "POST",
            transfer_path + "/finalize",
            {"manifest_revision": transfer["revision"], "file_checksums": checksums},
            transfer["revision"],
        ),
        ("cancel", "DELETE", transfer_path, None, transfer["revision"]),
    ]:
        status, value = other.request(method, selected, body, revision)
        assert 400 <= status < 500 and value["status"] == status, (action, status, value)
        encoded = json.dumps(value)
        assert file_id not in encoded and data["owner"]["id"] not in encoded
        denied[action] = {"status": status, "content_disclosed": False}
    for action, result in [
        ("put_chunk", other.chunk(transfer, 0, source)),
        ("download", other.raw("GET", path)),
    ]:
        status, _, raw = result
        assert 400 <= status < 500 and source not in raw
        value = json.loads(raw)
        assert value["status"] == status and file_id not in raw.decode()
        denied[action] = {"status": status, "content_disclosed": False}
    status, headers, raw = client.raw(
        "GET", "/entity-files/" + segment(file_id) + "/content?version=missing-version"
    )
    assert status >= 400 and json.loads(raw)["status"] == status and raw != source
    fixture.client_observations = {"observer": other.observations}
    return {
        "ranges": ranges,
        "unsatisfiable_range": unsatisfiable,
        "stale_content_revision": stale,
        "source_sha256": digest,
        "other_principal": denied,
        "unavailable_content": {
            "status": status,
            "selection": "unknown_explicit_version",
            "reported_as_empty": False,
            "current_bytes_substituted": False,
        },
    }
