"""Measured browser project, collection, guided record, edit and relationship flow."""

from forms_browser import SCORE, detail, guided, link, pending, settle, values
from forms_readback import expected
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect


def run(fixture, client, data):
    with browser(fixture) as b:
        page = b.page
        b.goto("/workspace")
        page.get_by_label("Workspace kind", exact=True).select_option("projects")
        page.get_by_label("Workspace code", exact=True).fill("STUDY")
        page.get_by_label("Workspace description", exact=True).fill("Research project · Größe 測定")
        page.get_by_label("Accessible destination", exact=True).select_option(data["space"]["id"])
        project_op = settle(
            b,
            fixture,
            client,
            pending(b, fixture, client, "Create workspace", keyboard=True),
            message="Workspace created.",
        )
        project = project_op["result"]["value"]
        b.goto("/records/collections/create")
        page.get_by_label("Exact type code", exact=True).fill("FORMS_STUDY")
        page.get_by_role("button", name="Load type", exact=True).click()
        expect(page.locator(".record-editor")).to_be_visible()
        page.get_by_label("Record code", exact=True).fill("MEASUREMENTS")
        page.get_by_label("Accessible destination", exact=True).select_option(project["id"])
        collection_op = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))
        collection = collection_op["result"]["value"]
        guided(b, data)
        values(b, data, "10", "Related specimen")
        target_op = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))
        target = target_op["result"]["value"]
        guided(b, data)
        values(b, data)
        page.get_by_label("Place record in", exact=True).select_option("collection")
        page.get_by_label("Accessible destination", exact=True).select_option(collection["id"])
        created_op = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))
        created = created_op["result"]["value"]
        detail(b, created)
        location = page.get_by_role("link", name="Collection · " + collection["id"], exact=True)
        expect(location).to_be_visible()
        guided(b, data, editing=created["id"])
        page.get_by_label(SCORE, exact=True).fill("8")
        edited_op = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))
        edited = edited_op["result"]["value"]
        assert edited["properties"]["FORMS_NOTES"] == created["properties"]["FORMS_NOTES"]
        detail(b, edited)
        reference_op = link(b, fixture, client, target, "semantic_reference")
        path = "/entities/objects/" + segment(created["id"])
        relations = client.get(path + "/relations")["items"]
        assert not any(r["kind"] == "parent_child" for r in relations)
        referenced = client.get(path)
        assert referenced["properties"]["FORMS_REFERENCE"] == {
            "kind": "object",
            "value": {"kind": "objects", "id": target["id"]},
        }
        parent_op = link(b, fixture, client, target, "parent_child")
        final = client.get(path)
        assert final["properties"] == referenced["properties"]
        page.get_by_label("Target record identifier", exact=True).fill("unavailable-fixture-target")
        page.get_by_role("button", name="Check target access", exact=True).click()
        expect(
            page.get_by_text(
                "The target is unavailable or not accessible. Check the identifier and your access.",
                exact=True,
            )
        ).to_be_visible()
        expect(page.get_by_role("button", name="Add relationship", exact=True)).to_be_disabled()
        b.capture("guided-create-edit-link.png")
        expected_final = expected(final)
        actions = {}
        for name, operation, keys in [
            ("create", created_op, ["id", "code", "type"]),
            ("edit", edited_op, ["id", "properties"]),
            ("semantic_reference", reference_op, ["id", "properties"]),
            ("parent_child", parent_op, ["id", "properties"]),
        ]:
            actions[name] = {
                "operation_state": operation["state"],
                "operation_id": operation["id"],
                "record_id": final["id"],
                "expected": {k: expected_final[k] for k in keys},
                "readback_scope": "Final native state after all browser mutations",
                "return_context_preserved": True,
            }
        submission = fixture.rows(
            "SELECT process_revision,node_id,entity_id,entity_revision FROM openmis_control.process_submission WHERE operation_id='"
            + created_op["id"]
            + "'"
        )
        assert (
            len(submission) == 1
            and submission[0]["process_revision"] == data["process"]["revision"]
        )
        return {
            "client": b.report(),
            "actions": actions,
            "native_ids": [created["id"], target["id"]],
            "expected_native": {created["id"]: expected_final, target["id"]: expected(target)},
            "project": project,
            "collection": collection,
            "semantic_reference": {"creates_parent_child_edge": False},
            "parent_child": {
                "creates_property_value": False,
                "source": created["id"],
                "target": target["id"],
            },
            "submission": {
                "revision": submission[0]["process_revision"],
                "control_only": True,
                "rows": submission,
            },
            "detail": {
                "identifiers_visible": True,
                "location_visible": True,
                "attribution_visible": True,
            },
            "inaccessible_target": {"identity_disclosed": False},
        }
