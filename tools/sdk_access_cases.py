"""All seventeen typed SDK access operations with canonical native checks."""

from forms_fixture import mutation
from governance_http import segment


def run(fixture, client):
    username = fixture.access_identity
    created = mutation(
        fixture,
        client,
        "POST",
        "/identities",
        {
            "user_name": username,
            "display_name": "SDK researcher Größe",
            "provider_id": "controlled-access",
            "provider_subject": username,
            "email": "sdk@example.invalid",
        },
    )["result"]["value"]
    ipath = "/identities/" + segment(created["id"])
    assert client.get(ipath) == created
    assert any(v["id"] == created["id"] for v in client.get("/identities?limit=200")["items"])
    assert client.get("/grants?subject_id=" + segment(created["id"]))["items"] == []
    identity = mutation(
        fixture,
        client,
        "PATCH",
        ipath,
        {"display_name": "Updated SDK researcher", "email": None},
        created["revision"],
    )["result"]["value"]
    assert client.get(ipath) == identity
    group = mutation(
        fixture,
        client,
        "POST",
        "/groups",
        {
            "code": "SDK_"
            + client.surface.upper().replace("-", "_")
            + "_"
            + str(fixture.writer["epoch"]),
            "description": "SDK group",
        },
    )["result"]["value"]
    gpath = "/groups/" + segment(group["id"])
    assert client.get(gpath) == group
    assert any(v["id"] == group["id"] for v in client.get("/groups?limit=200")["items"])
    group = mutation(
        fixture, client, "PATCH", gpath, {"description": "Updated SDK group"}, group["revision"]
    )["result"]["value"]
    member = mutation(
        fixture, client, "POST", gpath + "/memberships", {"identity_id": identity["id"]}
    )["result"]["value"]
    assert client.get(gpath + "/memberships")["items"] == [member]
    roles = client.get("/roles")["items"]
    assert "OBSERVER" in {role["code"] for role in roles}
    grant = mutation(
        fixture,
        client,
        "POST",
        "/grants",
        {
            "subject": {"kind": "group", "id": group["id"]},
            "role": "OBSERVER",
            "scope": {"kind": "space", "entity_id": "OM_FIXTURE"},
        },
    )["result"]["value"]
    assert client.get("/grants?subject_id=" + segment(group["id"]))["items"] == [grant]
    mutation(fixture, client, "DELETE", "/grants/" + segment(grant["id"]), None, grant["revision"])
    mutation(
        fixture, client, "DELETE", "/memberships/" + segment(member["id"]), None, member["revision"]
    )
    group = client.get(gpath)
    mutation(fixture, client, "DELETE", gpath, None, group["revision"])
    identity = client.get(ipath)
    mutation(fixture, client, "DELETE", ipath, None, identity["revision"])
    assert client.request("GET", ipath)[0] == 404
    assert client.request("GET", gpath)[0] == 404
    return {
        "created_identity": created["id"],
        "group": group["id"],
        "membership": member["id"],
        "grant": grant["id"],
        "implicit_grants": 0,
        "cleanup_readback_status": 404,
    }
