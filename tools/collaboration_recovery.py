"""Public record mutations, abrupt worker loss and independently verified recovery."""

import json
import uuid
from collections import Counter
from copy import deepcopy
from functools import partial

from files_data import specimen
from forms_fixture import mutation
from forms_readback import expected, read
from governance_http import segment
from native_fixture import write_json

POINTS = (
    "intent_durable",
    "before_prepare",
    "after_first_prepare",
    "after_all_prepares",
    "after_decision",
    "after_first_resolution",
    "after_all_resolutions",
    "after_publication",
    "response_lost",
)


def literal(value):
    return "'" + value.replace("'", "''") + "'"


def history(fixture, identity):
    return fixture.reference.rows(
        "openbis_prod",
        "SELECT to_jsonb(h) AS row FROM sample_properties_history h "
        "JOIN samples_all s ON s.id=h.samp_id WHERE s.perm_id="
        + literal(identity)
        + " ORDER BY h.id",
    )


def multiset(rows):
    return Counter(json.dumps(r, sort_keys=True, separators=(",", ":")) for r in rows)


def record_crash(fixture, client, data, *, point, obstruction=None, live=False):
    assert point in POINTS
    record = mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"][
        "value"
    ]
    path = "/entities/objects/" + segment(record["id"])
    before_history = history(fixture, record["id"])
    body = {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254740997"}}}
    key = str(uuid.uuid4())
    status, receipt = client.request("PATCH", path, body, record["revision"], key)
    assert status == 202 and receipt["state"] == "queued", (status, receipt)
    operation = receipt["id"]
    suspended = None
    if live:
        from collaboration_fencing import LiveOwner

        suspended = LiveOwner(fixture, operation)
        fault = suspended.start()
    else:
        fault = fixture.dispatch(operation, "collaboration:" + point)
    query = "SELECT id,state,decision,principal FROM openmis_control.operation WHERE id=" + literal(
        operation
    )
    participants_query = (
        "SELECT resource,kind,state,transaction_id FROM openmis_control.participant WHERE operation_id="
        + literal(operation)
        + " ORDER BY resource"
    )
    interrupted = fixture.rows(query)[0]
    participants = fixture.rows(participants_query)
    committed = POINTS.index(point) >= POINTS.index("after_decision")
    assert interrupted["decision"] == ("commit" if committed else None), interrupted
    write_json(
        fixture.root / "at-crash.json", {"operation": interrupted, "participants": participants}
    )
    terminal_replay = None
    if point in {"after_publication", "response_lost"}:
        before_replay = fixture.preserve()
        status, replay = client.request("PATCH", path, body, record["revision"], key)
        assert status == 202 and replay["state"] == "completed" and replay["id"] == operation
        after_replay = fixture.preserve()
        assert before_replay == after_replay
        terminal_replay = {
            "operation_id": replay["id"],
            "state": replay["state"],
            "native_before": before_replay,
            "native_after": after_replay,
        }
    extra, storage = {}, None
    if obstruction is not None:
        from collaboration_fencing import obstruct

        extra, storage = obstruct(fixture, client, operation, path, obstruction)
    if suspended is not None:
        extra = suspended.expire_and_probe()
    try:
        recovery = fixture.recover_fenced(operation, storage=storage, replay=True)
    finally:
        if suspended is not None:
            suspended.finish()
    settled, resolved = fixture.rows(query)[0], fixture.rows(participants_query)
    assert settled["state"] == ("completed" if committed else "failed"), settled
    assert settled["decision"] == ("commit" if committed else "abort"), settled
    assert all(p["state"] == ("committed" if committed else "aborted") for p in resolved)
    assert recovery["business_resubmissions"] == 0 and not recovery["pending_operations"]
    unresolved = fixture.reference.rows("postgres", "SELECT gid,database FROM pg_prepared_xacts")
    assert not unresolved
    after_history = history(fixture, record["id"])
    assert not multiset(before_history) - multiset(after_history)
    additions = multiset(after_history) - multiset(before_history)
    assert sum(additions.values()) == int(committed), additions
    wanted = deepcopy(record)
    if committed:
        wanted["properties"].update(body["properties"])
    native = read(fixture.reference, [record["id"]])[record["id"]]
    observed = {k: native[k] for k in ("id", "code", "type", "properties")}
    assert observed == expected(wanted), (observed, expected(wanted))
    return {
        **extra,
        "scope": "public-native-record-recovery",
        "operation_id": operation,
        "idempotency_key": key,
        "original_precondition": record["revision"],
        "admission_status": status,
        "fault": fault,
        "at_fault": interrupted,
        "required_participants": participants,
        "recovery": recovery,
        "settled": settled,
        "resolved_participants": resolved,
        "terminal_http_replay": terminal_replay,
        "native_readback": {
            "native": observed,
            "expected": expected(wanted),
            "origin": "native-api",
        },
        "native_history": {
            "before": before_history,
            "after": after_history,
            "new_closed_intervals": sum(additions.values()),
            "expected_new_closed_intervals": int(committed),
        },
        "worker_returned_success": False,
    }


CASES = {"recovery-" + p.replace("_", "-"): partial(record_crash, point=p) for p in POINTS}
