"""Reversible physical-fencing obstructions around a retained native file decision."""

import os
import stat
import subprocess
from copy import deepcopy
from pathlib import Path

from compatibility_handover import start_storage_probe
from files_crash import sha, stage
from files_data import prepare
from governance_http import segment
from native_fixture import write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def run(fixture, client, size):
    case = os.environ["OPENMIS_SCENARIO_CASE"]
    assert case in {"files-failed-fence", "files-inaccessible-participant"}
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    original, replacement = b"A" * size, b"B" * size
    initial, checksums = stage(
        client,
        {"kind": "entity_files", "owner": {"kind": "objects", "id": owner}, "parent_id": None},
        {"recovery obstruction ü.bin": original},
    )
    client.finalize(fixture, initial, checksums)
    resources = client.get("/transfers/" + segment(initial["id"]))["published_resources"]
    assert len(resources) == 1
    path = "/entity-files/" + segment(resources[0]["id"])
    entry = client.get(path)
    transfer, checksums = stage(
        client,
        {
            "kind": "entity_file_replacement",
            "file_id": entry["id"],
            "expected_revision": entry["revision"],
        },
        {"recovery obstruction ü.bin": replacement},
    )
    status, receipt = client.request(
        "POST",
        "/transfers/" + segment(transfer["id"]) + "/finalize",
        {"manifest_revision": transfer["revision"], "file_checksums": checksums},
        transfer["revision"],
    )
    assert status == 202 and receipt["state"] == "queued"
    operation = receipt["id"]
    fault = fixture.dispatch(operation, "files:after_storage_after_image")
    assert fault["worker_terminated"]
    affected_status, _, _ = client.raw("GET", path + "/content")
    assert affected_status == 503
    query = (
        "SELECT id,state,decision,owner_epoch FROM openmis_control.operation WHERE id='"
        + operation.replace("'", "''")
        + "'"
    )
    original_operation = fixture.rows(query)[0]
    assert original_operation["decision"] == "commit"
    assert original_operation["state"] != "completed"
    epoch = fixture.writer["epoch"]
    storage, _ = start_storage_probe(
        fixture.reference, epoch, Path(fixture.bindings["cycles"]["fencing_probe"])
    )
    fixture.stop()
    before = fixture.preserve()
    readonly = deepcopy(fixture.writer["readonly_files"])
    root = Path(fixture.storage_settings["state_root"])
    mode = stat.S_IMODE(root.stat().st_mode)
    try:
        if case == "files-failed-fence":
            # Existing, deliberately unmounted input: isolation preflight must
            # refuse the mismatch before granting a recovery generation.
            fixture.writer["readonly_files"].append(
                str(Path(fixture.settings["ui"]) / "index.html")
            )
        else:
            # The real participant is inaccessible, while its inode and bytes
            # remain retained. Restore only this fixture-created root's mode.
            root.chmod(0)
        try:
            fixture.recover_fenced(operation, storage=storage)
        except subprocess.CalledProcessError as error:
            failure = {"returncode": error.returncode, "stage": "physical_fencing"}
        else:
            raise AssertionError("Obstructed physical fencing unexpectedly admitted recovery")
    finally:
        fixture.writer["readonly_files"] = readonly
        root.chmod(mode)
    installation = fixture.rows("SELECT epoch,active_family,mode FROM openmis_control.installation")
    assert len(installation) == 1
    assert installation[0]["epoch"] == epoch and installation[0]["active_family"] == "openmis"
    if case == "files-failed-fence":
        assert installation[0]["mode"] == "blocked"
    retained = fixture.rows(query)[0]
    assert all(retained[k] == original_operation[k] for k in ("id", "decision", "owner_epoch"))
    assert retained["state"] != "completed"
    proofs = fixture.rows(
        "SELECT old_epoch,new_epoch,verified_at FROM openmis_control.writer_fence WHERE old_epoch="
        + str(epoch)
    )
    assert all(p["verified_at"] is None and p["new_epoch"] is None for p in proofs)
    assert not fixture.rows(
        "SELECT id FROM openmis_control.operation WHERE owner_epoch>" + str(epoch)
    )
    after = fixture.preserve()
    assert before == after, "Failed fencing changed retained native state"
    evidence = {
        "case": case,
        "fault": fault,
        "failed_fencing": failure,
        "installation_at_failure": installation,
        "fence_at_failure": proofs,
        "native_before_failed_fencing": before,
        "native_after_failed_fencing": after,
        "ownership_transferred": False,
        "success_acknowledged": False,
        "new_owner_writes": 0,
        "committed_content_deleted": False,
        "affected_read_status": affected_status,
        "original_decision": original_operation["decision"],
        "retained_decision": retained["decision"],
    }
    write_json(fixture.root / "failed-recovery-observations.json", evidence)
    recovery = fixture.recover_fenced(operation, storage=storage, replay=True)
    assert recovery["receipt_state"] == "completed" and not recovery["pending_operations"]
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    try:
        _, encoded = oracle.afs(
            "read", {}, encode_chunk(owner, "/recovery obstruction ü.bin", 0, size, b"")
        )
        native = decode_chunk(encoded)["data"]
        assert native == replacement
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    unresolved = fixture.rows(
        "SELECT resource,state FROM openmis_control.participant WHERE operation_id='"
        + operation.replace("'", "''")
        + "' AND state NOT IN ('committed','aborted')"
    )
    assert not unresolved
    evidence["after_fault_removed"] = {
        "resolved_from_retained_journal": recovery["business_resubmissions"] == 0,
        "unresolved_participants": unresolved,
        "native_sha256": sha(native),
        "expected_sha256": sha(replacement),
        "recovery": recovery,
    }
    return evidence
