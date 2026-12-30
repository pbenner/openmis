"""Canonical access changes reach two existing typed-client sessions on real APIs."""

from contextlib import ExitStack

import sdk_access_native as native
from collaboration_fixture import CollaborationFixture
from collaboration_recovery import literal
from files_http import FileClient
from forms_fixture import mutation
from governance_http import segment
from native_fixture import write_json
from sdk_client_fixture import SDKClient
from ui_proxy import relay


def visible(fixture, person, space):
    value = native.rows(
        fixture,
        "SELECT EXISTS(SELECT 1 FROM persons p JOIN role_assignments r ON "
        "(r.pers_id_grantee=p.id OR r.ag_id_grantee IN "
        "(SELECT ag_id FROM authorization_group_persons WHERE pers_id=p.id)) "
        "LEFT JOIN spaces s ON s.id=r.space_id WHERE p.id::text="
        + literal(person)
        + " AND p.is_active AND (p.expiry_timestamp IS NULL OR p.expiry_timestamp>clock_timestamp()) "
        "AND r.role_code IN ('OBSERVER','USER','POWER_USER','ETL_SERVER','ADMIN') "
        "AND (s.code="
        + literal(space)
        + " OR (r.space_id IS NULL AND r.project_id IS NULL))) AS allowed",
    )
    return value[0]["allowed"]


def run(fixture, clients):
    admin = clients["rust-async"]
    username = fixture.access_identity
    person = mutation(
        fixture,
        admin,
        "POST",
        "/identities",
        {
            "user_name": username,
            "display_name": "Permission acceptance researcher",
            "provider_id": "controlled-access",
            "provider_subject": username,
        },
    )["result"]["value"]
    person_path = "/identities/" + segment(person["id"])
    space = mutation(
        fixture,
        admin,
        "POST",
        "/entities/spaces",
        {
            "code": "SDK_PERMISSIONS_" + str(fixture.writer["epoch"]),
            "description": "Independent permission acceptance scope",
        },
    )["result"]["value"]
    path = "/entities/spaces/" + segment(space["id"])
    group = mutation(
        fixture,
        admin,
        "POST",
        "/groups",
        {
            "code": "SDK_PERMISSIONS_GROUP_" + str(fixture.writer["epoch"]),
            "description": "Session permission acceptance",
        },
    )["result"]["value"]
    group_path = "/groups/" + segment(group["id"])
    # Issue explicitly selected controlled sessions only after the configured
    # provider subject has an actual native identity. No credentials or grants
    # are provisioned by this fixture-only session issuance.
    fixture.settings["session_users"] = ["fixture_admin", "fixture_observer", username]
    fixture.stop()
    fixture.start()
    for client in clients.values():
        client.rebind(fixture.ready)
    original_ready = fixture.ready
    result, denied = {}, {}

    def reject(name, caller, method, route, body=None, revision=None, key=None):
        before = native.snapshot(fixture)
        status, problem = caller.request(method, route, body, revision, key)
        assert status in (401, 403, 404, 409, 412, 428), (name, status, problem)
        after = native.snapshot(fixture)
        assert after == before
        denied[name] = {
            "status": status,
            "code": problem["code"],
            "native_before": before,
            "native_after": after,
            "successful_history_entries_added": 0,
        }

    with ExitStack() as stack:
        second_ready = stack.enter_context(CollaborationFixture.replica(fixture))
        users = []
        bridges = []
        for index, ready in enumerate([original_ready, second_ready]):
            bridge = stack.enter_context(relay(ready))
            bridges.append(bridge)
            root = fixture.root / f"existing-session-{index}"
            root.mkdir(mode=0o700)
            user = SDKClient(
                ready,
                username,
                surface=admin.surface,
                driver=admin.driver,
                python=admin.python,
                relay=bridge,
                root=root,
                catalog=admin.catalog,
            )
            stack.callback(user.close)
            users.append(user)
        assert users[0].session["token"] != users[1].session["token"]
        assert original_ready["pid"] != second_ready["pid"]
        raw_user = FileClient(original_ready, username)
        raw_admin = FileClient(original_ready)
        sessions = [
            {
                "api_pid": u.ready["pid"],
                "endpoint": u.relay.endpoint,
                "native_identity_id": person["id"],
            }
            for u in users
        ]

        def observe(name, expected):
            actual = visible(fixture, person["id"], space["id"])
            statuses = [user.request("GET", path)[0] for user in users]
            assert actual is expected
            assert all((status == 200) is expected for status in statuses), (name, statuses)
            assert all(status in (200, 401, 403, 404) for status in statuses)
            value = {
                "existing_sessions": sessions,
                "native_effective_access": actual,
                "public_effective_access": all(status == 200 for status in statuses),
                "public_statuses": statuses,
                "stale_authorized_reads": sum(status == 200 for status in statuses)
                if not actual
                else 0,
            }
            result[name] = value
            return value

        observe("initial_no_grants", False)
        assert admin.get("/grants?subject_id=" + segment(person["id"]))["items"] == []
        reject("first_login_admin", raw_user, "POST", "/groups", {"code": group["id"] + "_DENIED"})
        direct = mutation(
            fixture,
            admin,
            "POST",
            "/grants",
            {
                "subject": {"kind": "identity", "id": person["id"]},
                "role": "OBSERVER",
                "scope": {"kind": "space", "entity_id": space["id"]},
            },
        )["result"]["value"]
        observe("grant_added", True)
        mutation(
            fixture, admin, "DELETE", "/grants/" + segment(direct["id"]), None, direct["revision"]
        )
        observe("grant_removed", False)
        shared = mutation(
            fixture,
            admin,
            "POST",
            "/grants",
            {
                "subject": {"kind": "group", "id": group["id"]},
                "role": "OBSERVER",
                "scope": {"kind": "space", "entity_id": space["id"]},
            },
        )["result"]["value"]
        member = mutation(
            fixture, admin, "POST", group_path + "/memberships", {"identity_id": person["id"]}
        )["result"]["value"]
        observe("membership_added", True)
        mutation(
            fixture,
            admin,
            "DELETE",
            "/memberships/" + segment(member["id"]),
            None,
            member["revision"],
        )
        observe("membership_removed", False)
        member = mutation(
            fixture, admin, "POST", group_path + "/memberships", {"identity_id": person["id"]}
        )["result"]["value"]
        observe("membership_restored", True)
        person = mutation(
            fixture,
            admin,
            "PATCH",
            person_path,
            {"active": False},
            admin.get(person_path)["revision"],
        )["result"]["value"]
        observe("identity_disabled", False)
        reject("disabled_identity", raw_user, "GET", path)
        person = mutation(
            fixture, admin, "PATCH", person_path, {"active": True}, person["revision"]
        )["result"]["value"]
        observe("identity_reenabled", True)
        reject(
            "researcher_admin_write", raw_user, "POST", "/groups", {"code": group["id"] + "_DENIED"}
        )
        reject(
            "group_self_promotion",
            raw_user,
            "POST",
            "/grants",
            {
                "subject": {"kind": "group", "id": group["id"]},
                "role": "ADMIN",
                "scope": {"kind": "instance"},
            },
        )
        scoped = mutation(
            fixture,
            admin,
            "POST",
            "/grants",
            {
                "subject": {"kind": "identity", "id": person["id"]},
                "role": "ADMIN",
                "scope": {"kind": "space", "entity_id": space["id"]},
            },
        )["result"]["value"]
        reject(
            "scope_escalation",
            raw_user,
            "POST",
            "/grants",
            {
                "subject": {"kind": "identity", "id": person["id"]},
                "role": "ADMIN",
                "scope": {"kind": "space", "entity_id": "OM_FIXTURE"},
            },
        )
        mutation(
            fixture, admin, "DELETE", "/grants/" + segment(scoped["id"]), None, scoped["revision"]
        )
        old_revision = person["revision"]
        person = mutation(
            fixture,
            admin,
            "PATCH",
            person_path,
            {"display_name": "Fresh native revision"},
            old_revision,
        )["result"]["value"]
        reject(
            "stale_revision",
            raw_admin,
            "PATCH",
            person_path,
            {"display_name": "Stale edit"},
            old_revision,
        )
        reject(
            "missing_precondition",
            raw_admin,
            "PATCH",
            person_path,
            {"display_name": "Missing condition"},
        )
        key = "permission-replay-" + str(fixture.writer["epoch"])
        group = admin.get(group_path)
        status, receipt = admin.request(
            "PATCH", group_path, {"description": "Replay original"}, group["revision"], key
        )
        assert status == 202 and fixture.dispatch(receipt["id"])["dispatch_status"] == "completed"
        reject(
            "changed_intent_replay",
            admin,
            "PATCH",
            group_path,
            {"description": "Changed replay"},
            group["revision"],
            key,
        )
        for index, user in enumerate(users):
            write_json(fixture.root / f"existing-session-{index}-calls.json", user.calls)
        result["session_requests"] = [r for bridge in bridges for r in bridge.requests]
        result["denied_requests"] = raw_user.observations + raw_admin.observations
        result["distinct_existing_sessions"] = True
        result["session_calls"] = [user.calls for user in users]
    mutation(
        fixture, admin, "DELETE", "/memberships/" + segment(member["id"]), None, member["revision"]
    )
    mutation(fixture, admin, "DELETE", "/grants/" + segment(shared["id"]), None, shared["revision"])
    mutation(fixture, admin, "DELETE", group_path, None, admin.get(group_path)["revision"])
    mutation(fixture, admin, "DELETE", person_path, None, admin.get(person_path)["revision"])
    result.update(
        denied=denied,
        tested_client=admin.surface,
        authentication_scope="Two independently issued controlled sessions for an explicitly bound, newly provisioned native identity; no identity-provider credential handshake is asserted by this case.",
    )
    return result
