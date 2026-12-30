"""Immutable process context, canonical revalidation and retained approved releases."""

import uuid
from copy import deepcopy

from files_crash import sha, stage
from files_guidance_setup import (
    completed,
    fault,
    process_count,
    registrations,
    reviewed,
    submissions,
    update_workspace,
)
from files_guided_readback import native
from forms_fixture import mutation
from governance_cases import blocked_preview, source_checks
from governance_http import segment
from native_fixture import write_json


def enqueue(client, transfer, checksums):
    status, receipt = client.request(
        "POST",
        "/transfers/" + segment(transfer["id"]) + "/finalize",
        {"manifest_revision": transfer["revision"], "file_checksums": checksums},
        transfer["revision"],
    )
    assert status == 202 and receipt["state"] == "queued", (status, receipt)
    return receipt["id"]


def denied(fixture, client, transfer, operation, before):
    receipt = client.get("/operations/" + segment(operation))
    assert receipt["state"] == "failed", receipt
    assert not submissions(fixture, operation)
    assert registrations(fixture) == before
    path = "/transfers/" + segment(transfer["id"])
    state = client.get(path)
    assert not state["published_resources"]
    if state["state"] in {"created", "uploading", "staged"}:
        status, cancelled = client.request("DELETE", path, revision=state["revision"])
        assert status == 202 and cancelled["state"] == "completed", (status, cancelled)
        assert client.get(path)["state"] == "cancelled"
    return {
        "operation_id": operation,
        "operation_state": receipt["state"],
        "error": receipt["error"],
        "native_registrations": 0,
        "submission_count": 0,
    }


def run(fixture, client, size):
    data = reviewed(fixture, client)
    target = data["target"]
    context = deepcopy(target["process_context"])
    original = b"G" * size
    request = {
        "target": target,
        "files": [{"file_key": "raw", "logical_path": "guided ü.bin", "size_bytes": str(size)}],
    }
    key = str(uuid.uuid4())
    before = registrations(fixture)
    status, initial = client.request("POST", "/transfers", request, key=key)
    assert status == 202 and initial["state"] == "completed", (status, initial)
    transfer = initial["result"]["value"]
    assert process_count(fixture, context) == 0
    report = {"staged": {"target": transfer["target"], "submission_count": 0}}
    changed = deepcopy(request)
    changed["target"]["process_context"]["node_id"] = "different-node"
    status, conflict = client.request("POST", "/transfers", changed, key=key)
    assert status == 409, (status, conflict)
    report["changed_context_same_key"] = {"status": status, "code": conflict["code"]}
    path = "/transfers/" + segment(transfer["id"])
    retained = client.get(path)
    assert retained["target"] == target
    report["staged_after_rejected_change"] = {"target": retained["target"]}
    assert client.chunk(transfer, 0, original)[0] == 204
    checksums = [{"file_key": "raw", "sha256": sha(original)}]
    assert process_count(fixture, context) == 0
    report["uploading"] = {"submission_count": 0}
    operation = enqueue(client, transfer, checksums)
    outcome = fixture.dispatch(operation, "after_commit_decision")
    assert outcome["dispatch_status"] == "recovering"
    assert client.get(path)["state"] == "publishing"
    assert not submissions(fixture, operation)
    assert process_count(fixture, context) == 0
    report["publishing"] = {"submission_count": 0, "operation_id": operation}
    outcome = fixture.dispatch(operation, resume_decided=True)
    assert outcome["dispatch_status"] == "completed"
    report["completed"] = completed(fixture, operation, context, before)

    # Authoritative source evidence changes outside OpenMIS. Refresh the proposal
    # to prove the verifier observes revocation; immutable approved catalog and
    # published process snapshots must still support the staged registration.
    withdrawn, checksums = stage(client, target, {"withdrawn-source ü.bin": original})
    release_path = "/schema-catalog/" + segment(data["reviewed_release"]["id"])
    release_before = client.get(release_path)
    uris = fixture.source(data["proposal"], [data["release"]], revoked=True)
    withdrawn_proposal = client.review(data["proposal"], uris)
    assert withdrawn_proposal["state"] != "approved"
    assert blocked_preview(client, withdrawn_proposal) == 422
    before_checks = source_checks(fixture)
    before = registrations(fixture)
    result = client.finalize(fixture, withdrawn, checksums)
    assert source_checks(fixture) == before_checks
    assert client.get(release_path) == release_before
    report["source_withdrawn"] = dict(
        completed(fixture, result["id"], context, before),
        pinned_source_preserved=True,
        fresh_external_review_requested=False,
        source_proposal_state=withdrawn_proposal["state"],
        source_signal="authoritative review revoked after approved catalog publication",
        source_checks_before_finalization=before_checks,
        source_checks_after_finalization=source_checks(fixture),
    )

    revalidation = {}
    for label in (
        "permission_revoked",
        "native_definition_changed",
        "process_workspace_restricted",
    ):
        transfer, checksums = stage(client, target, {label + ".bin": original})
        operation = enqueue(client, transfer, checksums)
        before = registrations(fixture)
        kind = None
        if label == "process_workspace_restricted":
            space = mutation(
                fixture,
                client,
                "POST",
                "/entities/spaces",
                {"code": f"GUIDANCE_OTHER_{fixture.writer['epoch']}"},
            )["result"]["value"]
            update_workspace(client, data["process"], {"kind": "spaces", "id": space["id"]})
            kind = {"kind": "workspace_access", "writable_space": data["forms"]["space"]["id"]}
        elif label == "native_definition_changed":
            kind = {"kind": "property_datatype", "property_code": "FILES_SCORE"}
        if kind is not None:
            fault(fixture, kind)
        else:
            fixture.permission_fault()
        try:
            if label == "process_workspace_restricted":
                assert (
                    client.get("/entities/objects/" + segment(data["owner"]["id"]))["id"]
                    == data["owner"]["id"]
                )
                status, _ = client.request("GET", "/processes/" + segment(data["process"]["id"]))
                assert status == 404
            elif label == "native_definition_changed":
                assert fixture.reference.rows(
                    "openbis_prod",
                    "SELECT t.code FROM property_types p JOIN data_types t ON t.id=p.daty_id "
                    "WHERE p.code='FILES_SCORE'",
                ) == [{"code": "REAL"}]
            fixture.dispatch(operation)
        finally:
            if kind is not None:
                fault(fixture, kind, restore=True)
            else:
                fixture.permission_fault(restore=True)
            if label == "process_workspace_restricted":
                update_workspace(client, data["process"], data["process"]["workspace"])
        revalidation[label] = denied(fixture, client, transfer, operation, before)
    report["revalidation"] = revalidation
    write_json(fixture.root / "guided-before-recovery.json", report)

    transfer, checksums = stage(client, target, {"decided-recovery ü.bin": original})
    before = registrations(fixture)
    operation = enqueue(client, transfer, checksums)
    crashed = fixture.dispatch(operation, "files:after_storage_after_image")
    assert crashed["worker_terminated"]
    assert not submissions(fixture, operation)
    recovery = fixture.recover_fenced(operation, replay=True, reclaim_staging=True)
    assert recovery["receipt_state"] == "completed" and not recovery["pending_operations"]
    report["decided_recovery"] = completed(fixture, operation, context, before)
    report["recovery"] = recovery
    report["native_readback"] = native(
        fixture,
        {k: report[k] for k in ("completed", "source_withdrawn", "decided_recovery")},
        original,
    )
    return report
