"""Private fixture operations and measured public collaboration helpers."""

import json
from contextlib import contextmanager
from pathlib import Path

from compatibility_fixture import private
from compatibility_scenarios import connections
from files_data import specimen
from files_http import FileClient
from forms_fixture import mutation
from forms_readback import expected, read
from governance_http import segment
from native_fixture import write_json


def fault(fixture, selected):
    original = connections(fixture.worker_settings, Path(fixture.writer["settings"]).parent)
    participants = original["mutation"]["participants"]
    connection = next(
        p["connection"]
        for p in participants
        if p["resource"] == original["mutation"]["main_resource"]
    )
    number = len(list(fixture.ipc.glob("collaboration-native-*.json")))
    path = fixture.ipc / f"collaboration-native-{number}.json"
    private(
        path,
        json.dumps(
            {
                "format": "openmis.governance-worker/1",
                "fixture_only": True,
                "core": fixture.broker_core,
                "action": {
                    "kind": "collaboration_native_fault",
                    "connection": connection,
                    "fault": selected,
                },
            }
        )
        + "\n",
    )
    result = fixture.reference.engine(
        [
            "exec",
            fixture.broker,
            fixture.writer["worker"],
            "governance-worker",
            "--settings",
            "/ipc/" + path.name,
        ]
    )
    observed = json.loads(result.stdout)
    write_json(fixture.root / f"native-fault-{number}.json", observed)
    return observed


@contextmanager
def second_writer(fixture, data):
    selected = {
        "kind": "observer_grant",
        "space": data["forms"]["space"]["id"],
        "restore": False,
        "backup": "/ipc/collaboration-observer-grant.json",
    }
    assert fault(fixture, selected)["fixture_grant_created"]
    try:
        yield FileClient(fixture.ready, principal="fixture_observer")
    finally:
        assert fault(fixture, dict(selected, restore=True))["fixture_grant_removed"]


def create(fixture, client, data):
    return mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"]["value"]


def path(record):
    return "/entities/objects/" + segment(record["id"])


def reject(fixture, client, record, body, *, status=412):
    before = fixture.preserve()
    admitted, receipt = client.request("PATCH", path(record), body, record["revision"])
    assert admitted == 202 and receipt["state"] == "queued"
    dispatch = fixture.dispatch(receipt["id"])
    receipt = client.get("/operations/" + segment(receipt["id"]))
    assert receipt["state"] == "failed" and receipt["error"]["status"] == status, (
        receipt,
        dispatch,
    )
    after = fixture.preserve()
    assert before == after
    return {
        "admission_status": admitted,
        "operation_state": receipt["state"],
        "problem_status": receipt["error"]["status"],
        "native_state": {"before": before, "after": after},
        "successful_history_entries_added": 0,
        "operation_id": receipt["id"],
    }


def readback(reference, record):
    native = read(reference, [record["id"]])[record["id"]]
    native = {k: native[k] for k in ("id", "code", "type", "properties")}
    assert native == expected(record)
    return {
        "native_origin": "native-api",
        "openmis_origin": "public-http",
        "native": native,
        "openmis": expected(record),
    }
