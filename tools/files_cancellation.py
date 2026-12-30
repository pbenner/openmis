"""Cancellation and evaluated expiry on either side of an actual durable decision."""

import time
import uuid
from pathlib import Path

from files_crash import sha, stage
from files_data import prepare
from files_fixture import FilesFixture
from files_http import FileClient
from governance_http import segment
from native_fixture import digest, write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def inventory(root):
    return {p.relative_to(root).as_posix(): digest(p) for p in root.rglob("*") if p.is_file()}


def one(fixture, client, size, mode, decided):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    original, replacement, unrelated = b"A" * size, b"B" * size, b"unrelated stop-check bytes"
    initial, checksums = stage(
        client,
        {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": owner},
            "parent_id": None,
        },
        {"stop ü.bin": original, "unrelated.bin": unrelated},
    )
    client.finalize(fixture, initial, checksums)
    published = client.get("/transfers/" + segment(initial["id"]))["published_resources"]
    entries = [client.get("/entity-files/" + segment(r["id"])) for r in published]
    source = next(e for e in entries if e["name"] == "stop ü.bin")
    transfer, checksums = stage(
        client,
        {
            "kind": "entity_file_replacement",
            "file_id": source["id"],
            "expected_revision": source["revision"],
        },
        {"stop ü.bin": replacement},
    )
    tid = "'" + transfer["id"].replace("'", "''") + "'"
    tokens = fixture.rows(
        "SELECT staging_token FROM openmis_control.transfer_chunk WHERE transfer_id=" + tid
    )
    assert tokens
    staging = Path(fixture.broker_core["files"]["staging_root"])
    chunks = [staging / r["staging_token"] for r in tokens]
    assert all(p.is_file() and digest(p) == sha(replacement) for p in chunks)
    status, queued = client.request(
        "POST",
        "/transfers/" + segment(transfer["id"]) + "/finalize",
        {"manifest_revision": transfer["revision"], "file_checksums": checksums},
        transfer["revision"],
    )
    assert status == 202 and queued["state"] == "queued", queued
    fault = fixture.dispatch(
        queued["id"], "files:" + ("after_decision" if decided else "after_all_prepares")
    )
    before_cleanup = inventory(staging)
    rejected = fixture.maintenance(int(time.time()), reclaim=True, expect_failure=True)
    assert inventory(staging) == before_cleanup
    retry = None
    if mode == "cancel":
        key = str(uuid.uuid4())
        status, stop = client.request(
            "DELETE",
            "/transfers/" + segment(transfer["id"]),
            revision=transfer["revision"],
            key=key,
        )
        if decided:
            assert status == 409, (status, stop)
        else:
            assert status == 202 and stop["state"] == "completed", (status, stop)
            repeated_status, retry = client.request(
                "DELETE",
                "/transfers/" + segment(transfer["id"]),
                revision=transfer["revision"],
                key=key,
            )
            assert repeated_status == status and retry == stop
    else:
        at = fixture.rows("SELECT expires_at FROM openmis_control.transfer WHERE id=" + tid)[0][
            "expires_at"
        ]
        stop = fixture.maintenance(at, expire=True)
        assert stop["expiry"]["retained" if decided else "stopped"] == 1, stop
    result = fixture.recover_fenced(queued["id"], replay=True, reclaim_staging=True)
    final = fixture.rows("SELECT state FROM openmis_control.transfer WHERE id=" + tid)[0]
    assert final["state"] == (
        "committed" if decided else "cancelled" if mode == "cancel" else "expired"
    ), final
    assert all(not p.exists() for p in chunks), (
        "Accepted terminal-transfer chunks remain after fenced cleanup"
    )
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    observed = {}
    try:
        for path, length in [("/stop ü.bin", size), ("/unrelated.bin", len(unrelated))]:
            _, body = oracle.afs("read", {}, encode_chunk(owner, path, 0, length, b""))
            raw = decode_chunk(body)["data"]
            assert len(raw) == length
            observed[path] = sha(raw)
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    assert observed["/stop ü.bin"] == sha(replacement if decided else original)
    assert observed["/unrelated.bin"] == sha(unrelated)
    return {
        "fault": fault,
        "stop": stop,
        "recovery": result,
        "published_resources": [] if not decided else [source["id"]],
        "staging_removed_after_fenced_recovery": all(not p.exists() for p in chunks),
        "unrelated_bytes_unchanged": observed["/unrelated.bin"] == sha(unrelated),
        "operation_state": result["receipt_state"],
        "commit_reversed": decided and final["state"] != "committed",
        "committed_sha256": observed["/stop ü.bin"],
        "source_sha256": sha(replacement),
        "native_publications": int(observed["/stop ü.bin"] == sha(replacement)),
        "stale_cleanup_owner": {**rejected, "deleted_bytes": 0},
        "cancel_retry": {"duplicate_effects": 0, "observed": retry is not None},
    }


def run(fixture, client, size):
    report = {}
    for index, (mode, decided) in enumerate(
        (("cancel", False), ("expire", False), ("cancel", True), ("expire", True))
    ):
        name = mode + ("_after_decision" if decided else "_before_decision")
        if index:
            root = fixture.root / name
            root.mkdir(mode=0o700)
            selected = FilesFixture(fixture.settings, root)
            try:
                selected.enter()
                other = FileClient(selected.ready)
                report[name] = one(selected, other, size, mode, decided)
                write_json(root / "http-observations.json", other.observations)
            finally:
                selected.leave()
            fixture.cycles.transitions.extend(selected.cycles.transitions)
        else:
            report[name] = one(fixture, client, size, mode, decided)
        write_json(fixture.root / (name + ".json"), report[name])
    report["cancel_retry"] = report["cancel_before_decision"]["cancel_retry"]
    report["stale_cleanup_owner"] = report["cancel_before_decision"]["stale_cleanup_owner"]
    return report
