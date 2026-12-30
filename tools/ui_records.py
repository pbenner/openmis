"""Identical record and collaboration actions in the browser and packaged client."""

from collaboration_browser_lifecycle import CONFIRM, MESSAGES
from collaboration_native import path, second_writer
from collaboration_recovery import history, multiset
from files_guidance_setup import fault
from forms_browser import NOTES, SCORE
from forms_fixture import mutation, prepare
from governance_http import segment
from ui_actions import button, heading, label, pending, search_ready, settle, submit


def record_route(record, editing=False):
    return "/records/objects/id/" + segment(record["id"]) + ("/edit" if editing else "")


def value(page, selector):
    return page.evaluate("return arguments[0].value", [page.visible(selector)])


def form(page, space):
    page.goto("/records/objects/create")
    page.fill(label("Exact type code"), "FORMS_SPECIMEN")
    page.click(button("Load type"))
    page.visible({"css": ".record-editor"})
    page.select(label("Place record in"), value="space")
    page.select(label("Accessible destination"), value=space["id"])


def reconcile(page, fixture, client, other, record, *, activate=None, enter=None):
    activate, enter = activate or page.click, enter or page.fill
    page.goto(record_route(record, True))
    enter(label(SCORE), "9007199254741011")
    winner = mutation(
        fixture,
        other,
        "PATCH",
        path(record),
        {
            "properties": {
                "FORMS_NOTES": {"kind": "multiline_text", "value": "Second editor · Größe 測定"}
            }
        },
        record["revision"],
    )["result"]["value"]
    receipt = pending(page, client, activate=activate)
    fixture.dispatch(receipt["id"])
    rejected = client.get("/operations/" + segment(receipt["id"]))
    assert rejected["state"] == "failed" and rejected["error"]["status"] == 412
    page.visible(button("Reload and compare"))
    assert page.find({"text": "Record saved."}) is None
    assert value(page, label(SCORE)) == "9007199254741011"
    activate(button("Reload and compare"))
    panel = {"css": ".record-reconciliation"}
    page.contains(panel, "9007199254741011")
    page.contains(panel, record["properties"]["FORMS_SCORE"]["value"])
    assert page.disabled(button("Continue with reviewed values"))
    activate(label("Keep my input for " + SCORE))
    activate(button("Continue with reviewed values"))
    assert value(page, label(NOTES)) == winner["properties"]["FORMS_NOTES"]["value"]
    completed = submit(page, fixture, client, activate=activate)
    current = client.get(path(record))
    assert current == completed["result"]["value"]
    assert current["properties"]["FORMS_SCORE"]["value"] == "9007199254741011"
    assert current["properties"]["FORMS_NOTES"] == winner["properties"]["FORMS_NOTES"]
    return current, {"failed_operation": rejected["id"], "completed_operation": completed["id"]}


def run(fixture, client, connected):
    page = connected.page
    data = prepare(fixture, client)

    def make(space):
        return {
            "type_code": "FORMS_SPECIMEN",
            "placement": {"kind": "space", "parent_id": space["id"]},
            "properties": {"FORMS_SCORE": {"kind": "integer", "value": "5"}},
        }

    hidden_space = mutation(
        fixture,
        client,
        "POST",
        "/entities/spaces",
        {"code": "GUI_HIDDEN_" + str(fixture.writer["epoch"])},
    )["result"]["value"]
    hidden = mutation(fixture, client, "POST", "/entities/objects", make(hidden_space))["result"][
        "value"
    ]
    search_ready(page, client)
    access = {"kind": "workspace_access", "writable_space": data["space"]["id"]}
    fault(fixture, access)
    results = {}

    def checked(action, readback, **facts):
        visible = page.evaluate("return document.body.innerText")
        assert hidden["id"] not in visible and hidden["code"] not in visible
        status, denied = client.request("GET", path(hidden))
        assert status == 404 and "properties" not in denied
        results[action] = {
            "public_readback_matches": True,
            "unauthorized_data_disclosed": False,
            "public_readback": readback,
            **facts,
        }

    try:
        page.goto("/workspace")
        page.fill(label("Filter records on this page"), data["space"]["code"])
        page.visible({"role": "link", "name": data["space"]["code"]})
        page.contains({"css": ".catalog-list"}, data["space"]["id"])
        checked("list", client.get("/entities/spaces"))

        form(page, data["space"])
        page.fill(label(SCORE), "9007199254740993")
        page.fill(label(NOTES), "Graphical record · Größe\n測定")
        completed = submit(page, fixture, client)
        record = completed["result"]["value"]
        assert client.get(path(record)) == record
        page.click({"role": "link", "name": "View saved record"})
        page.visible(heading(record["code"]))
        page.contains({"css": "body"}, record["id"])
        assert record["properties"]["FORMS_NOTES"]["value"] == "Graphical record · Größe\n測定"
        checked("create", record)

        search_ready(page, client)
        page.goto("/records")
        page.fill(label("Identifier, code or name"), record["code"])
        page.fill(label("Entity type code"), "FORMS_SPECIMEN")
        page.click(button("Search records"))
        page.visible({"role": "link", "name": record["code"]})
        ids = page.evaluate(
            "return [...document.querySelectorAll('.search-result .record-id')].map(e=>e.textContent)"
        )
        assert ids == [record["id"]]
        page.click({"role": "link", "name": record["code"]})
        page.visible(heading(record["code"]))
        checked("search", client.get(path(record)))

        page.goto(record_route(record, True))
        page.fill(label(NOTES), "Edited graphical record · Größe 測定")
        completed = submit(page, fixture, client)
        record = client.get(path(record))
        assert record == completed["result"]["value"]
        assert record["properties"]["FORMS_SCORE"]["value"] == "9007199254740993"
        checked("edit", record)

        target = mutation(fixture, client, "POST", "/entities/objects", make(data["space"]))[
            "result"
        ]["value"]
        page.goto(record_route(record))
        page.select(label("Relationship meaning"), value="parent_child")
        page.fill(label("Target record identifier"), target["id"])
        page.click(button("Check target access"))
        relation = submit(page, fixture, client, "Add relationship", "Relationship saved.")
        page.click({"role": "link", "name": target["id"], "index": 0})
        page.visible(heading(target["code"]))
        page.click({"role": "link", "name": "← Previous record"})
        page.visible(heading(record["code"]))
        checked("link", relation["result"])
        record = client.get(path(record))

        with second_writer(fixture, {"forms": data}) as other:
            record, reconciliation = reconcile(page, fixture, client, other, record)
        checked("reconcile", record, **reconciliation)

        page.goto(record_route(record, True))
        page.fill(label(SCORE), "9007199254741013")
        prior = history(fixture, record["id"])
        connected.relay.drop_next_write = True
        first = len(connected.requests)
        accepted = pending(page, client)
        page.visible(button("Retry the same request"))
        assert page.find({"text": "Record saved."}) is None
        assert value(page, label(SCORE)) == "9007199254741013"
        page.click(button("Retry the same request"))
        page.visible(button("Refresh save status"))
        writes = [
            r
            for r in connected.requests[first:]
            if r["method"] == "PATCH" and r["path"] == "/api/v1" + path(record)
        ]
        assert len(writes) == 2
        for field in ("request_sha256", "idempotency_key", "precondition"):
            assert writes[0][field] == writes[1][field] and writes[0][field]
        completed = settle(page, fixture, client, accepted)
        record = client.get(path(record))
        assert record == completed["result"]["value"]
        after = history(fixture, record["id"])
        assert not multiset(prior) - multiset(after)
        assert sum((multiset(after) - multiset(prior)).values()) == 1
        results["lost_reply"] = {
            "duplicate_effects": 0,
            "operation_id": accepted["id"],
            "requests": writes,
        }
        results["pending"] = {"success_shown": False}

        page.goto(record_route(record))
        expected = client.get(path(record) + "/history?limit=25")
        assert expected["items"]
        panel = {"css": ".file-history"}
        for entry in expected["items"]:
            page.contains(panel, entry["at"])
            page.contains(panel, entry["actor_id"] or "Actor not recorded")
        page.contains(panel, "9007199254741013")
        checked("history", expected)

        for action in ("delete", "restore"):
            page.goto(record_route(record))
            name = "Delete record" if action == "delete" else "Restore record"
            assert page.disabled(button(name))
            page.click(label(CONFIRM))
            completed = submit(
                page,
                fixture,
                client,
                name,
                MESSAGES[action],
                status_label="Refresh lifecycle status",
            )
            record = client.get(path(record))
            assert record["lifecycle"] == ("trashed" if action == "delete" else "active")
            checked(action, record, operation_id=completed["id"])
        page.screenshot(fixture.root / "records-collaboration.png")
        results["all_record_workflows_verified"] = True
        return results
    finally:
        fault(fixture, access, restore=True)
