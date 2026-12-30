"""Seventeen public administration operations with independent native projections."""

import uuid

import sdk_access_native as native
from collaboration_recovery import literal
from forms_fixture import mutation
from governance_http import segment

READERS = {
    "identity": native.identity,
    "group": native.group,
    "membership": native.membership,
    "grant": native.grant,
}


def run(fixture, clients):
    client = clients["rust-async"]
    actor = client.session["identity_id"]
    result = {}
    code = "SDK_NATIVE_" + str(fixture.writer["epoch"])

    def checked(name, public, actual, **extra):
        assert public == actual, (name, public, actual)
        result[name] = {"passed": True, "public": public, "native": actual, **extra}

    def write(name, kind, method, path, body=None, before=None):
        revision = before["revision"] if before else None
        key = str(uuid.uuid4())
        previous_events = native.events(fixture, code)
        status, receipt = client.request(method, path, body, revision, key)
        assert status == 202 and receipt["state"] == "queued", (status, receipt)
        dispatched = fixture.dispatch(receipt["id"])
        assert dispatched["dispatch_status"] == "completed", dispatched
        receipt = client.get("/operations/" + segment(receipt["id"]))
        assert receipt["state"] == "completed", receipt
        value = receipt["result"]["value"]
        identity = before["id"] if method == "DELETE" else value["id"]
        actual = READERS[kind](fixture, identity)
        if method == "DELETE":
            if kind in {"identity", "group"}:
                assert client.request("GET", path)[0] == 404
            elif kind == "membership":
                assert not any(
                    v["id"] == identity
                    for v in client.get("/groups/" + segment(before["group_id"]) + "/memberships")[
                        "items"
                    ]
                )
            else:
                assert not any(
                    v["id"] == identity
                    for v in client.get("/grants?subject_id=" + segment(before["subject"]["id"]))[
                        "items"
                    ]
                )
        public = native.projection(value, actual)
        before_replay = native.snapshot(fixture)
        replay_status, replay = client.request(method, path, body, revision, key)
        assert (
            replay_status == 202
            and replay["id"] == receipt["id"]
            and replay["state"] == "completed"
        )
        assert native.snapshot(fixture) == before_replay
        jobs = fixture.rows(
            "SELECT id,principal FROM openmis_control.job WHERE idempotency_key=" + literal(key)
        )
        assert len(jobs) == 1 and jobs[0]["id"] == receipt["id"] and jobs[0]["principal"] == actor
        new_events = [e for e in native.events(fixture, code) if e not in previous_events]
        if name == "delete_group":
            assert len(new_events) == 1 and new_events[0]["actor"] == actor
        else:
            assert new_events == []
        native_actor, origin = None, "not_recorded_by_native_schema"
        if name in {"create_identity", "create_group", "create_grant"}:
            table, field = {
                "identity": ("persons", "id::text"),
                "group": ("authorization_groups", "code"),
                "grant": ("role_assignments", "id::text"),
            }[kind]
            native_actor = native.rows(
                fixture,
                "SELECT pers_id_registerer::text AS actor FROM "
                + table
                + " WHERE "
                + field
                + "="
                + literal(identity),
            )[0]["actor"]
            origin = "native_registration"
        elif new_events:
            native_actor, origin = new_events[0]["actor"], "native_deletion_event"
        assert native_actor is None or native_actor == actor
        checked(
            name,
            public,
            actual,
            operation_state=receipt["state"],
            operation_id=receipt["id"],
            operation_actor_id=actor,
            native_actor_id=native_actor,
            native_actor_origin=origin,
            native_history=new_events,
            duplicate_effects=0,
            replay_operation_id=replay["id"],
        )
        return value

    person = write(
        "create_identity",
        "identity",
        "POST",
        "/identities",
        {
            "user_name": fixture.access_identity,
            "display_name": "Native SDK researcher Größe",
            "email": "native-sdk@example.invalid",
            "provider_id": "controlled-access",
            "provider_subject": fixture.access_identity,
        },
    )
    ipath = "/identities/" + segment(person["id"])
    value = client.get(ipath)
    actual = native.identity(fixture, person["id"])
    checked("get_identity", native.projection(value, actual), actual)
    value = next(v for v in client.get("/identities?limit=200")["items"] if v["id"] == person["id"])
    checked(
        "list_identities",
        [native.projection(value, actual)],
        [actual],
        selection={"identity_id": person["id"]},
    )
    assert client.get("/grants?subject_id=" + segment(person["id"]))["items"] == []
    person = write(
        "update_identity",
        "identity",
        "PATCH",
        ipath,
        {"display_name": "Updated native SDK researcher", "email": None},
        person,
    )
    group = write(
        "create_group",
        "group",
        "POST",
        "/groups",
        {"code": code, "description": "Native comparison"},
    )
    gpath = "/groups/" + segment(group["id"])
    value = client.get(gpath)
    actual = native.group(fixture, code)
    checked("get_group", native.projection(value, actual), actual)
    value = next(v for v in client.get("/groups?limit=200")["items"] if v["id"] == code)
    checked(
        "list_groups", [native.projection(value, actual)], [actual], selection={"group_id": code}
    )
    group = write(
        "update_group", "group", "PATCH", gpath, {"description": "Updated native comparison"}, group
    )
    member = write(
        "create_membership",
        "membership",
        "POST",
        gpath + "/memberships",
        {"identity_id": person["id"]},
    )
    actual = native.membership(fixture, member["id"])
    values = client.get(gpath + "/memberships")["items"]
    assert len(values) == 1
    checked("list_memberships", [native.projection(values[0], actual)], [actual])
    checked(
        "list_roles",
        sorted(v["code"] for v in client.get("/roles")["items"]),
        native.roles(fixture),
        compared_fields=["code"],
    )
    grant = write(
        "create_grant",
        "grant",
        "POST",
        "/grants",
        {
            "subject": {"kind": "group", "id": code},
            "role": "OBSERVER",
            "scope": {"kind": "space", "entity_id": "OM_FIXTURE"},
        },
    )
    values = client.get("/grants?subject_id=" + segment(code))["items"]
    assert len(values) == 1
    actual = native.grant(fixture, grant["id"])
    checked("list_grants", [native.projection(values[0], actual)], [actual])
    write("delete_grant", "grant", "DELETE", "/grants/" + segment(grant["id"]), before=grant)
    write(
        "delete_membership",
        "membership",
        "DELETE",
        "/memberships/" + segment(member["id"]),
        before=member,
    )
    write("delete_group", "group", "DELETE", gpath, before=client.get(gpath))
    write("delete_identity", "identity", "DELETE", ipath, before=client.get(ipath))
    followup = mutation(
        fixture,
        client,
        "POST",
        "/groups",
        {"code": code + "_JAVA", "description": "Rust-created group for native follow-up"},
    )["result"]["value"]
    assert len(result) == 17
    return {
        "tested_client": client.surface,
        "operations": result,
        "request_actor_id": actor,
        "native_followup_edit": {
            "passed": False,
            "code": followup["code"],
            "expected_before": {"code": followup["code"], "description": followup["description"]},
        },
        "native_history_scope": "Only group deletion has a native history event; other action attribution remains in the separate durable operation receipt.",
    }
