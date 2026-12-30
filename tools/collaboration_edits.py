"""Two native writers, full canonical drift, and lock-time authorization checks."""

from collaboration_history import compare as compare_history
from collaboration_history import public as public_history
from collaboration_native import create, fault, path, readback, reject, second_writer
from forms_fixture import mutation
from governance_http import segment


def stale(fixture, client, data):
    record = create(fixture, client, data)
    missing, _ = client.request("PATCH", path(record), {"properties": {}})
    assert missing == 428
    sessions = []
    with second_writer(fixture, data) as other:
        for caller in (client, other):
            session = caller.get("/auth/session")
            opened = caller.get(path(record))
            assert opened == record
            sessions.append(
                {
                    "actor_id": session["identity"]["id"],
                    "session_id": session["id"],
                    "opened_revision": opened["revision"],
                }
            )
        winner = mutation(
            fixture,
            other,
            "PATCH",
            path(record),
            {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741003"}}},
            record["revision"],
        )
        assert winner["result"]["value"]["modified"]["actor_id"] == sessions[1]["actor_id"]
        loser = reject(
            fixture,
            client,
            record,
            {
                "properties": {
                    "FORMS_NOTES": {
                        "kind": "multiline_text",
                        "value": "stale input must not overwrite",
                    }
                }
            },
        )
        final = client.get(path(record))
        assert final == winner["result"]["value"]
    destination = mutation(
        fixture,
        client,
        "POST",
        "/entities/spaces",
        {"code": f"COLLAB_DEST_{fixture.writer['epoch']}"},
    )["result"]["value"]
    cases = {}
    for dimension in ("properties", "placement", "relationships", "lifecycle"):
        target = create(fixture, client, data)
        if dimension == "relationships":
            child = create(fixture, client, data)
            mutation(
                fixture,
                client,
                "POST",
                "/relations",
                {
                    "kind": "parent_child",
                    "source": {"kind": "objects", "id": target["id"]},
                    "target": {"kind": "objects", "id": child["id"]},
                },
            )
            target = client.get(path(target))
        drift = fault(
            fixture,
            {
                "kind": "canonical_drift",
                "record": target["id"],
                "dimension": dimension,
                "destination": destination["id"] if dimension == "placement" else None,
            },
        )
        changed = client.get(path(target))
        assert changed["revision"] != target["revision"]
        rejected = reject(
            fixture,
            client,
            target,
            {
                "properties": {
                    "FORMS_NOTES": {
                        "kind": "multiline_text",
                        "value": "must not overwrite canonical drift",
                    }
                }
            },
        )
        cases[dimension] = {
            **drift,
            **rejected,
            "canonical_revision_before": target["revision"],
            "canonical_revision_after": changed["revision"],
        }
    intervals, _ = public_history(client, record["id"])
    fixture.leave()
    return {
        "sessions": sessions,
        "initial_revision": record["revision"],
        "missing_precondition": {"status": missing},
        "winner": {"operation_state": winner["state"], "record": final},
        "loser": loser,
        "after_rejection": final,
        "canonical_revision_cases": cases,
        "fixture_grants_restored": True,
        "native_readback": readback(fixture.reference, final),
        "attributed_history": compare_history(fixture.reference, {record["id"]: intervals}),
    }


def revoked(fixture, client, data):
    record = create(fixture, client, data)
    status, admitted = client.request(
        "PATCH",
        path(record),
        {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741005"}}},
        record["revision"],
    )
    assert status == 202 and admitted["state"] == "queued"
    fixture.permission_fault()
    try:
        before = fixture.preserve()
        fixture.dispatch(admitted["id"])
        read_status, hidden = client.request("GET", path(record))
        receipt_status, hidden_receipt = client.request(
            "GET", "/operations/" + segment(admitted["id"])
        )
        assert read_status == 404 and "properties" not in hidden
        assert receipt_status == 404 and "result" not in hidden_receipt
        after = fixture.preserve()
        assert before == after
    finally:
        fixture.permission_fault(restore=True)
    failed = client.get("/operations/" + segment(admitted["id"]))
    assert failed["state"] == "failed" and failed["error"]["status"] in (403, 404)
    assert client.get(path(record)) == record
    intervals, _ = public_history(client, record["id"])
    fixture.leave()
    return {
        "admission": {"status": status, "authorized": True},
        "execution": {"authorized": False},
        "revocation_before_locked_validation": True,
        "operation_state": failed["state"],
        "problem_status": failed["error"]["status"],
        "native_state": {"before": before, "after": after},
        "successful_history_entries_added": 0,
        "revoked_read": {"status": read_status, "restricted_data_disclosed": False},
        "revoked_operation_read": {"status": receipt_status, "restricted_data_disclosed": False},
        "fixture_grants_restored": True,
        "attributed_history": compare_history(fixture.reference, {record["id"]: intervals}),
    }
