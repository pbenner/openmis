"""Abrupt native file publication failures followed by physically fenced recovery."""

import hashlib
import os
import uuid

from files_data import prepare
from files_http import CHUNK_BYTES
from governance_http import segment
from native_fixture import write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def stage(client, target, contents):
    status, receipt = client.request(
        "POST",
        "/transfers",
        {
            "target": target,
            "files": [
                {"file_key": str(i), "logical_path": name, "size_bytes": str(len(raw))}
                for i, (name, raw) in enumerate(contents.items())
            ],
        },
    )
    assert status == 202 and receipt["state"] == "completed", (status, receipt)
    transfer = receipt["result"]["value"]
    checksums = []
    for file in transfer["files"]:
        raw = contents[file["logical_path"]]
        for index, offset in enumerate(range(0, len(raw), CHUNK_BYTES)):
            assert (
                client.chunk(
                    transfer,
                    int(file["first_chunk_index"]) + index,
                    raw[offset : offset + CHUNK_BYTES],
                )[0]
                == 204
            )
        checksums.append({"file_key": file["file_key"], "sha256": sha(raw)})
    return transfer, checksums


def run(fixture, client, size, *, data=None, point=None, partial=None):
    if partial is None:
        partial = os.environ.get("OPENMIS_SCENARIO_CASE") == "files-partial-publication-readers"
    point = (
        "after_storage_after_image"
        if partial
        else point or os.environ["OPENMIS_SCENARIO_CASE"].removeprefix("files-crash-")
    )
    if partial:
        size = 2 * CHUNK_BYTES + 7
    data = prepare(fixture, client) if data is None else data
    owner = data["owner"]["id"]
    original, replacement, unrelated = b"A" * size, b"B" * size, b"unrelated native bytes\x00\xff"
    initial, checksums = stage(
        client,
        {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": owner},
            "parent_id": None,
        },
        {"crash ü.bin": original, "unrelated.bin": unrelated},
    )
    client.finalize(fixture, initial, checksums)
    published = client.get("/transfers/" + segment(initial["id"]))["published_resources"]
    entries = [client.get("/entity-files/" + segment(r["id"])) for r in published]
    source = next(e for e in entries if e["name"] == "crash ü.bin")
    probe = None
    if partial:
        from files_partial import Probe

        probe = Probe(fixture, client, owner, source, original, replacement)
        source = client.get("/entity-files/" + segment(source["id"]))
    transfer, checksums = stage(
        client,
        {
            "kind": "entity_file_replacement",
            "file_id": source["id"],
            "expected_revision": source["revision"],
        },
        {"crash ü.bin": replacement},
    )
    before = fixture.preserve()
    write_json(fixture.root / "native-before-crash.json", before)
    key = str(uuid.uuid4())
    status, queued = client.request(
        "POST",
        "/transfers/" + segment(transfer["id"]) + "/finalize",
        {"manifest_revision": transfer["revision"], "file_checksums": checksums},
        transfer["revision"],
        key,
    )
    assert status == 202 and queued["state"] == "queued", (status, queued)
    operation = queued["id"]
    fault = fixture.dispatch(operation, "files:" + point)
    identity = "'" + operation.replace("'", "''") + "'"
    at_fault = fixture.rows(
        "SELECT id,state,decision FROM openmis_control.operation WHERE id=" + identity
    )[0]
    tickets = fixture.rows(
        "SELECT resource,kind,state,transaction_id FROM openmis_control.participant WHERE operation_id="
        + identity
        + " ORDER BY resource"
    )
    write_json(
        fixture.root / "at-crash.json",
        {"operation": at_fault, "participants": tickets, "fault": fault},
    )
    committed = point not in {
        "before_prepare",
        "after_first_prepare",
        "after_all_prepares",
        "after_staging_fsync",
    }
    assert at_fault["decision"] == ("commit" if committed else None), at_fault
    http_replay = None
    if point in {"after_publication", "response_lost"}:
        before_replay = fixture.preserve()
        status, replay = client.request(
            "POST",
            "/transfers/" + segment(transfer["id"]) + "/finalize",
            {"manifest_revision": transfer["revision"], "file_checksums": checksums},
            transfer["revision"],
            key,
        )
        assert status == 202 and replay["state"] == "completed" and replay["id"] == operation, (
            status,
            replay,
        )
        after_replay = fixture.preserve()
        assert before_replay == after_replay
        http_replay = {
            "operation_id": replay["id"],
            "state": replay["state"],
            "duplicate_effects": 0,
            "native_before": before_replay,
            "native_after": after_replay,
        }
    extra = probe.interrupted(operation) if probe else {}
    if probe:
        at_fault["barrier"] = "held"
    result = fixture.recover_fenced(
        operation, replay=True, observe=probe.recovered if probe else None
    )
    extra.update(result.get("readback", {}))
    settled = fixture.rows(
        "SELECT id,state,decision FROM openmis_control.operation WHERE id=" + identity
    )[0]
    resolved = fixture.rows(
        "SELECT resource,kind,state,transaction_id FROM openmis_control.participant WHERE operation_id="
        + identity
        + " ORDER BY resource"
    )
    assert all(t["state"] == ("committed" if committed else "aborted") for t in resolved), resolved
    prepared = fixture.reference.rows(
        "postgres",
        "SELECT gid FROM pg_prepared_xacts WHERE gid LIKE 'om:"
        + operation.replace("'", "''")
        + ":%'",
    )
    assert not prepared
    after = fixture.preserve()
    write_json(fixture.root / "native-after-crash.json", after)
    # Native AFS replacement edits bytes and native versions, not database history.
    assert before["history"] == after["history"], (before["history"], after["history"])
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    observed = {}
    expected = {
        "/crash ü.bin": sha(replacement if committed else original),
        "/unrelated.bin": sha(unrelated),
    }
    try:
        for path, length in [("/crash ü.bin", size), ("/unrelated.bin", len(unrelated))]:
            digest = hashlib.sha256()
            for offset in range(0, length, CHUNK_BYTES):
                count = min(CHUNK_BYTES, length - offset)
                _, body = oracle.afs("read", {}, encode_chunk(owner, path, offset, count, b""))
                raw = decode_chunk(body)["data"]
                assert len(raw) == count
                digest.update(raw)
            observed[path] = digest.hexdigest()
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    assert observed == expected, observed
    persisted = fixture.rows(
        "SELECT state FROM openmis_control.transfer WHERE id='"
        + transfer["id"].replace("'", "''")
        + "'"
    )[0]
    assert (persisted["state"] == "committed") == committed, persisted
    return {
        **extra,
        "operation_id": operation,
        "fault": fault,
        "required_participants": [p["resource"] for p in tickets],
        "at_fault": {**at_fault, "success_acknowledged": False},
        "recovery": {
            "former_owner_fenced": bool(fixture.cycles.transitions[-1].get("recovery_epoch")),
            "unresolved_prepared": prepared,
            "unresolved_storage": [
                p
                for p in resolved
                if p["kind"] == "storage" and p["state"] not in {"committed", "aborted"}
            ],
            "resolved_participants": [p["resource"] for p in resolved],
            "business_resubmissions": result["business_resubmissions"],
            "operation_state": settled["state"],
            "decision": settled["decision"],
            "native_publications": int(observed["/crash ü.bin"] == sha(replacement)),
            "native_history_delta": [],
            "expected_native_history_delta": [],
            "observed_files": observed,
            "expected_files": expected,
        },
        "replay": result["replay"],
        "http_replay_after_lost_response": http_replay,
        "unrelated_files_preserved": observed["/unrelated.bin"] == sha(unrelated),
        "native_readback": {"matches_committed_state": observed == expected},
    }
