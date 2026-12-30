"""A 10 GiB native upload, interrupted body, restart/resume and streaming readback."""

import hashlib
import time
from pathlib import Path
from urllib.request import Request

from files_data import prepare
from files_http import CHUNK_BYTES
from files_measurements import measured
from fixture_transport import UnixConnection
from governance_http import segment
from native_fixture import write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk

SIZE = 10 * 1024**3


def content(index):
    # Original deterministic bytes, generated one fixed-size chunk at a time.
    return index.to_bytes(8, "big") * (CHUNK_BYTES // 8)


def accepted(client, path):
    found, cursor, visited = [], None, set()
    while True:
        suffix = "?limit=100" + ("&cursor=" + segment(cursor) if cursor is not None else "")
        page = client.get(path + "/chunks" + suffix)
        rows = page["items"]
        found.extend(int(row["index"]) for row in rows)
        cursor = page["page"]["next_cursor"]
        if cursor is None:
            return found
        assert cursor not in visited
        visited.add(cursor)


def interrupt(client, path, index):
    raw = content(index)
    connection = UnixConnection(client.ready["socket"], "localhost", timeout=30)
    try:
        connection.putrequest("PUT", "/api/v1" + path + f"/chunks/{index}")
        for name, value in {
            "Authorization": "Bearer " + client.session["token"],
            "Content-Type": "application/octet-stream",
            "Content-Length": str(len(raw)),
            "X-Chunk-Sha256": hashlib.sha256(raw).hexdigest(),
        }.items():
            connection.putheader(name, value)
        connection.endheaders()
        connection.send(raw[:65_536])
        # Close with an incomplete declared body. The actual HTTP stream must
        # fail; no accepted chunk receipt may be fabricated from this prefix.
    finally:
        connection.close()
    return {"index": index, "declared_bytes": len(raw), "sent_bytes": 65_536}


def download(client, path):
    digest, size = hashlib.sha256(), 0
    with client.opener.open(
        Request(
            client.ready["endpoint"] + "/api/v1" + path,
            headers={"Authorization": "Bearer " + client.session["token"]},
        ),
        timeout=120,
    ) as response:
        assert response.status == 200
        while raw := response.read(65_536):
            digest.update(raw)
            size += len(raw)
            if size % (1024**3) == 0:
                print(f"Public download verified {size} bytes", flush=True)
    return {"size_bytes": size, "sha256": digest.hexdigest()}


def run(fixture, client, size):
    assert size == SIZE, "This measured scenario requires exactly 10 GiB"
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    target = {"kind": "entity_files", "owner": {"kind": "objects", "id": owner}, "parent_id": None}
    name = "large interrupted ü.bin"
    request = {
        "target": target,
        "files": [{"file_key": "raw", "logical_path": name, "size_bytes": str(size)}],
    }
    status, created = client.request("POST", "/transfers", request)
    assert status == 202 and created["state"] == "completed", (status, created)
    transfer = created["result"]["value"]
    path = "/transfers/" + segment(transfer["id"])
    digest = hashlib.sha256()
    timings = {}
    with measured(fixture) as measurements:
        started = time.monotonic()
        measurements.phase = "upload_before_interruption"
        for index in range(16):
            raw = content(index)
            assert client.chunk(transfer, index, raw)[0] == 204
            digest.update(raw)
        broken = interrupt(client, path, 16)
        assert accepted(client, path) == list(range(16))
        tokens = {
            row["staging_token"]
            for row in fixture.rows(
                "SELECT staging_token FROM openmis_control.transfer_chunk WHERE transfer_id='"
                + transfer["id"].replace("'", "''")
                + "'"
            )
        }
        staging = Path(fixture.storage_settings["staging_root"])
        deadline = time.monotonic() + 30
        while {p.name for p in staging.iterdir()} != tokens:
            assert time.monotonic() < deadline, "Interrupted private chunk was not reclaimed"
            time.sleep(0.05)
        measurements.phase = "service_restart"
        measurements.capture_payload("before-restart")
        fixture.stop()
        fixture.start()
        client.rebind(fixture.ready)
        retained = accepted(client, path)
        assert retained == list(range(16))
        measurements.phase = "resumed_upload"
        for index in range(16, size // CHUNK_BYTES):
            raw = content(index)
            assert client.chunk(transfer, index, raw)[0] == 204
            digest.update(raw)
            if index % 128 == 127:
                write_json(
                    fixture.root / "large-transfer-progress.json",
                    {
                        "phase": measurements.phase,
                        "acknowledged_bytes": (index + 1) * CHUNK_BYTES,
                        "total_bytes": size,
                    },
                )
                print(f"Accepted {(index + 1) * CHUNK_BYTES} / {size} bytes", flush=True)
        assert accepted(client, path) == list(range(size // CHUNK_BYTES))
        expected = {"size_bytes": size, "sha256": digest.hexdigest()}
        checkpoint = {
            "transfer": transfer,
            "source": expected,
            "interruption": broken,
            "retained_chunk_indices": retained,
            "accepted_chunks_resent": 0,
        }
        write_json(fixture.root / "large-transfer-checkpoint.json", checkpoint)
        timings["upload_including_restart_seconds"] = time.monotonic() - started
        measurements.phase = "publication"
        started = time.monotonic()
        print("Publishing the complete 10 GiB transfer", flush=True)
        receipt = client.finalize(
            fixture, transfer, [{"file_key": "raw", "sha256": expected["sha256"]}]
        )
        timings["publication_seconds"] = time.monotonic() - started
        final = client.get(path)
        assert len(final["published_resources"]) == 1 and final["state"] == "committed"
        entry_path = "/entity-files/" + segment(final["published_resources"][0]["id"])
        entry = client.get(entry_path)
        checkpoint.update(operation=receipt, published_transfer=final, entry=entry)
        write_json(fixture.root / "large-transfer-checkpoint.json", checkpoint)
        measurements.phase = "streaming_download"
        started = time.monotonic()
        print("Streaming the published 10 GiB file through OpenMIS", flush=True)
        observed = download(client, entry_path + "/content?version=" + segment(entry["version"]))
        assert observed == expected
        timings["public_download_seconds"] = time.monotonic() - started
        measurements.phase = "cancellation"
        request["files"][0]["logical_path"] = "cancelled large ü.bin"
        status, pending = client.request("POST", "/transfers", request)
        assert status == 202
        cancelled = pending["result"]["value"]
        assert client.chunk(cancelled, 0, content(0))[0] == 204
        cpath = "/transfers/" + segment(cancelled["id"])
        status, result = client.request("DELETE", cpath, revision=cancelled["revision"])
        assert status == 202 and result["state"] == "completed", (status, result)
        cancelled = client.get(cpath)
        assert cancelled["state"] == "cancelled" and not cancelled["published_resources"]
        measurements.capture_payload("completed")
    report = measurements.report()
    assert not report["memory_observer_errors"] and report["peak_aggregate_rss_bytes"] > 0
    if fixture.settings.get("load_metrics") is True:
        assert report["payload_allocations"]["services_observed"] == 2
        assert report["payload_allocation_budget_verified"], report["payload_allocations"]
    for phase in ("resumed_upload", "streaming_download"):
        reads = [
            r
            for r in report["interactive_requests"]
            if r["phase"] == phase and r["finished_phase"] == phase
        ]
        assert reads and all(r.get("status") == 200 for r in reads), (phase, reads)
    openmis = {
        "scope": "10-GiB-native-streaming-observation",
        "transfer_id": transfer["id"],
        "operation_id": receipt["id"],
        "source": expected,
        "timings": timings,
        "public_download": observed,
        "interruption": broken,
        "retained_chunk_indices": retained,
        "accepted_chunks_resent": 0,
        "cancellation": {
            "state": cancelled["state"],
            "published_resources": cancelled["published_resources"],
        },
        "measurements": report,
    }
    # Preserve the measured application phase independently; this is not a case
    # pass until native readback and the outer preservation checks also succeed.
    write_json(fixture.root / "large-transfer-openmis-result.json", openmis)
    print("Checking cancellation and handing over to native openBIS", flush=True)
    fixture.leave()
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    native = hashlib.sha256()
    started = time.monotonic()
    try:
        for offset in range(0, size, CHUNK_BYTES):
            _, body = oracle.afs(
                "read", {}, encode_chunk(owner, "/" + name, offset, CHUNK_BYTES, b"")
            )
            raw = decode_chunk(body)["data"]
            assert len(raw) == CHUNK_BYTES
            native.update(raw)
            if (offset + CHUNK_BYTES) % (128 * CHUNK_BYTES) == 0:
                print(f"Native AFS verified {offset + CHUNK_BYTES} / {size} bytes", flush=True)
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    assert native.hexdigest() == expected["sha256"]
    return {
        **openmis,
        "native_download": {
            "sha256": native.hexdigest(),
            "size_bytes": size,
            "seconds": time.monotonic() - started,
        },
    }
