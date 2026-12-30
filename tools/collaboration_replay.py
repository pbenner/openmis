"""Exact public retries across independent replicas and retained receipt tombstones."""

import uuid

from collaboration_history import compare as compare_history
from collaboration_history import public as public_history
from collaboration_recovery import history, literal, multiset
from collaboration_transport import lose_response
from files_data import specimen
from files_http import FileClient
from forms_fixture import mutation
from forms_readback import expected, read
from governance_http import segment


def run(fixture, client, data):
    record = mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"][
        "value"
    ]
    path = "/entities/objects/" + segment(record["id"])
    key = str(uuid.uuid4())
    body = {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254740999"}}}
    before_history = history(fixture, record["id"])
    loss = lose_response(client, path, body, record["revision"], key)
    operation = loss["receipt"]["id"]
    replays = {}

    def replay(phase, caller, expected_state):
        before = fixture.preserve()
        status, receipt = caller.request("PATCH", path, body, record["revision"], key)
        assert status == 202 and receipt["id"] == operation and receipt["state"] == expected_state
        after = fixture.preserve()
        assert before == after
        replays[phase] = {
            "operation_id": receipt["id"],
            "idempotency_key": key,
            "precondition": record["revision"],
            "state": receipt["state"],
            "new_business_submissions": 0,
            "native_before": before,
            "native_after": after,
        }
        return receipt

    replay("while_pending", client, "queued")
    dispatched = fixture.dispatch(operation)
    assert dispatched["dispatch_status"] == "completed", dispatched
    completed = replay("after_commit", client, "completed")
    current = client.get(path)
    assert current == completed["result"]["value"] and current["revision"] != record["revision"]
    with fixture.replica() as ready:
        replica = FileClient(ready)
        # A session issued by the first service is accepted on the second one.
        replica.session = client.session
        replay("other_replica", replica, "completed")
        replica_pids = [client.ready["pid"], ready["pid"]]
        assert replica_pids[0] != replica_pids[1]
    status, changed = client.request(
        "PATCH", path, {"description": "Changed intent"}, record["revision"], key
    )
    assert status == 409, (status, changed)
    aged = fixture.control(
        "UPDATE openmis_control.operation SET completed_at=clock_timestamp()-interval '8 days' "
        "WHERE id=" + literal(operation) + " AND state='completed' RETURNING id;"
    )
    assert aged.strip() == operation
    pruned = fixture.prune_operation_results()
    assert pruned["pruned_results"] == 1, pruned
    pruned_receipt = replay("after_pruning", client, "completed")
    assert pruned_receipt["result_pruned"] is True and "result" not in pruned_receipt
    assert pruned_receipt["result_identity"]
    tombstone = fixture.rows(
        "SELECT id,operation_id,idempotency_key,encode(request_digest,'hex') AS request_digest,"
        "allocated_ids,result_identity,result_pruned FROM openmis_control.operation WHERE id="
        + literal(operation)
    )[0]
    assert tombstone["idempotency_key"] == key and tombstone["result_pruned"] is True
    assert fixture.rows(
        "SELECT count(*) AS n FROM openmis_control.job WHERE idempotency_key=" + literal(key)
    ) == [{"n": 1}]
    observer = FileClient(fixture.ready, principal="fixture_observer")
    other_status, other_receipt = observer.request("GET", "/operations/" + segment(operation))
    assert other_status == 404 and "result" not in other_receipt
    fixture.permission_fault()
    try:
        revoked_status, denied = client.request("PATCH", path, body, record["revision"], key)
        assert revoked_status == 404 and "result" not in denied, (revoked_status, denied)
    finally:
        fixture.permission_fault(restore=True)
    after_history = history(fixture, record["id"])
    additions = multiset(after_history) - multiset(before_history)
    assert not multiset(before_history) - multiset(after_history)
    assert sum(additions.values()) == 1
    # Read the native actor from the changed current property, independently of
    # the HTTP receipt's attribution, before handing the writer back to Java.
    native_actor = fixture.reference.rows(
        "openbis_prod",
        "SELECT p.pers_id_author::text AS actor FROM sample_properties p "
        "JOIN samples_all s ON s.id=p.samp_id JOIN sample_type_property_types a ON a.id=p.stpt_id "
        "JOIN property_types t ON t.id=a.prty_id WHERE t.code='FORMS_SCORE' AND s.perm_id="
        + literal(record["id"]),
    )[0]["actor"]
    assert native_actor == current["modified"]["actor_id"] == client.session["identity_id"]
    intervals, _ = public_history(client, record["id"])
    fixture.leave()
    native = read(fixture.reference, [record["id"]])[record["id"]]
    native = {k: native[k] for k in ("id", "code", "type", "properties")}
    assert native == expected(current)
    return {
        "scope": "public-native-response-loss-replicas-pruning",
        "lost_response": loss,
        "original_operation_id": operation,
        "idempotency_key": key,
        "original_precondition": record["revision"],
        "current_revision": current["revision"],
        "operation_state": completed["state"],
        "replays": replays,
        "replica_pids": replica_pids,
        "changed_intent_same_key": {"status": status},
        "native_effect_count": sum(additions.values()),
        "duplicate_history_entries": sum(additions.values()) - 1,
        "native_actor_id": native_actor,
        "requested_actor_id": client.session["identity_id"],
        "tombstone": tombstone,
        "pruning": pruned,
        "pruned_receipt": pruned_receipt,
        "native_readback": {
            "native_origin": "native-api",
            "openmis_origin": "public-http",
            "native": native,
            "openmis": expected(current),
        },
        "native_history": {"before": before_history, "after": after_history},
        "attributed_history": compare_history(fixture.reference, {record["id"]: intervals}),
        "other_principal_receipt_status": other_status,
        "revoked_access_replay_status": revoked_status,
    }
