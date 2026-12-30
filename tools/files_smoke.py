"""Measured native service wiring; not the complete US4 acceptance claim."""

import hashlib
import time

from files_http import CHUNK_BYTES
from forms_fixture import mutation, prepare
from governance_http import segment
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = mutation(
        fixture,
        client,
        "POST",
        "/entities/objects",
        {
            "type_code": "FORMS_SPECIMEN",
            "placement": {"kind": "space", "parent_id": data["space"]["id"]},
            "properties": {
                "FORMS_SCORE": {"kind": "integer", "value": "9007199254740993"},
                "FORMS_STAGE": {
                    "kind": "vocabulary",
                    "value": {"vocabulary_code": "FORMS_STAGES", "term_code": "RECEIVED"},
                },
            },
            "process_context": data["context"],
        },
    )["result"]["value"]
    assert 0 < size <= CHUNK_BYTES, "The service smoke check has a one-chunk payload budget"
    contents = {
        "raw ü.bin": bytes(range(251)) * (size // 251) + bytes(range(size % 251)),
        "empty.txt": b"",
        "small.txt": b"actual native files",
    }
    request = {
        "target": {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": owner["id"]},
            "parent_id": None,
        },
        "files": [
            {"file_key": str(i), "logical_path": path, "size_bytes": str(len(raw))}
            for i, (path, raw) in enumerate(contents.items())
        ],
    }
    status, created = client.request("POST", "/transfers", request)
    assert status == 202 and created["state"] == "completed", (status, created)
    transfer = client.get("/transfers/" + segment(created["result"]["value"]["id"]))
    checksums = []
    for file in transfer["files"]:
        raw = contents[file["logical_path"]]
        sha = hashlib.sha256(raw).hexdigest()
        checksums.append({"file_key": file["file_key"], "sha256": sha})
        if raw:
            result = client.chunk(transfer, int(file["first_chunk_index"]), raw)
            assert result[0] == 204, (result[0], result[2].decode(errors="replace"))
    receipt = client.finalize(fixture, transfer, checksums)
    final = client.get("/transfers/" + segment(transfer["id"]))
    assert final["state"] == "committed" and len(final["published_resources"]) == len(contents), (
        final
    )
    observed = {}
    for resource in final["published_resources"]:
        path = "/entity-files/" + segment(resource["id"])
        entry = client.get(path)
        status, headers, raw = client.raw(
            "GET", path + "/content?version=" + segment(entry["version"])
        )
        assert status == 200 and raw == contents[entry["name"]], (status, entry)
        observed["/" + entry["name"]] = {
            "size": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        }
    deadline = time.monotonic() + 60
    while True:
        status, page = client.request(
            "POST",
            "/search",
            {
                "kinds": ["objects"],
                "filter": {
                    "kind": "predicate",
                    "field": "id",
                    "operator": "eq",
                    "value": {"kind": "text", "value": owner["id"]},
                },
                "limit": 2,
            },
        )
        assert status == 200, page
        if page["page"]["index_status"] == "ready":
            assert [v["id"] for v in page["items"]] == [owner["id"]], page
            break
        assert time.monotonic() < deadline, "Native search projection did not become ready"
        time.sleep(0.1)
    return {
        "scope": "native-file-service-smoke",
        "owner": owner["id"],
        "transfer": final,
        "operation": receipt["id"],
        "openmis_bytes": observed,
        "search": page["page"],
    }


def native_readback(fixture, result):
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    observed = {}
    try:
        for path, expected in result["openmis_bytes"].items():
            _, body = oracle.afs(
                "read", {}, encode_chunk(result["owner"], path, 0, expected["size"], b"")
            )
            chunk = decode_chunk(body)
            # The decoder retains the independently returned framing fields.
            raw = chunk["data"]
            observed[path] = {"size": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    assert observed == result["openmis_bytes"], observed
    return observed
