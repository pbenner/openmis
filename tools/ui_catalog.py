"""Shared G01/G02/G12/G13 interactions and approved-release withdrawal regression."""

from copy import deepcopy
from urllib.parse import unquote, urlsplit

from governance_cases import (
    blocked_preview,
    catalog,
    process_draft,
    publish,
    selector,
    source_checks,
    update_quality_catalog,
)
from governance_http import segment
from governance_native import apply
from ui_actions import button, heading, label, submit


def withdrawn_process(fixture, client, page, entries, quality):
    bundle = deepcopy(quality["bundle"])
    score = next(
        p
        for p in bundle["definitions"]["propertyDefinitions"]
        if p["ref"]["code"] == "QUALITY_SCORE"
    )
    score["label"]["default"] = "Reviewed quality score"
    proposal = client.proposal(quality, bundle)
    proposal = client.review(proposal, fixture.source(proposal, entries))
    assert proposal["state"] == "approved"
    preview = client.preview(selector(proposal), client.get("/capabilities")["model_revision"])
    assert preview["can_apply"], "Reviewed fixture definitions must be native-compatible"
    operation, dispatched = apply(fixture, client, preview)
    assert operation["state"] == "completed" and dispatched["dispatch_status"] == "completed"
    releases = [
        r for r in client.get("/schema-catalog")["items"] if r["proposal_id"] == proposal["id"]
    ]
    assert len(releases) == 1

    # Metadata activation invalidates the search projection. Wait for its
    # explicitly reported readiness rather than interpreting rebuilding as an
    # empty installation or supplying invented workspace results.
    def workspaces_ready():
        value = client.get("/entities/spaces")
        if value["page"].get("index_status") != "ready":
            return None
        assert value["items"], "The ready fixture has no accessible workspace"
        return value

    workspace_page = page.wait(workspaces_ready, "Workspace search did not become ready")
    body = process_draft(client, releases[0])
    body["name"] = "Published reviewed workflow " + str(fixture.writer["epoch"])
    process = publish(client, body)
    path = "/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"])
    before = client.get(path)
    changed = client.review(proposal, fixture.source(proposal, entries, revoked=True))
    assert changed["state"] != "approved" and blocked_preview(client, changed) == 422
    checks = source_checks(fixture)
    page.goto("/records/objects/create")
    page.click({"text": "Process guidance (optional)"})
    page.click(button(body["name"] + " · Measure quality · Output · QUALITY_SPECIMEN"))
    page.visible({"css": ".record-editor"})
    page.fill(label("Record code"), "GUI_WITHDRAW_" + str(fixture.writer["epoch"]))
    page.select(label("Place record in"), value="space")
    page.select(label("Accessible destination"), value=body["workspace"]["id"])
    page.fill({"css": '[data-property="QUALITY_SCORE"] input'}, "13")
    created = submit(page, fixture, client)
    record = created["result"]["value"]
    actual = client.get("/entities/objects/" + segment(record["id"]))
    assert actual["properties"]["QUALITY_SCORE"] == {"kind": "integer", "value": "13"}
    assert source_checks(fixture) == checks and client.get(path) == before
    page.click({"role": "link", "name": "View saved record"})
    page.visible(heading(actual["code"]))
    return {
        "process_id": process["id"],
        "published_revision": process["revision"],
        "revoked_proposal_state": changed["state"],
        "operation_id": created["id"],
        "public_readback": actual,
        "source_checks_unchanged": True,
        "workspace_index_status": workspace_page["page"]["index_status"],
    }


def run(fixture, client, connected):
    page = connected.page
    entries, releases = catalog(client)
    quality, bam = (
        releases["org.openmis.fixtures.quality"],
        releases["org.bamresearch.bam-masterdata"],
    )
    # Each environment runs on the same disposable installation. Previously
    # approved proposals and newer releases must not replace the supplied
    # baseline this catalog-update scenario explicitly exercises.
    baselines = [
        e
        for e in entries
        if e["package_id"] == "org.openmis.fixtures.quality"
        and e["version"] == "1.0.0"
        and e["proposal_id"] is None
    ]
    assert len(baselines) == 1
    quality = dict(
        baselines[0],
        bundle=client.get("/schema-catalog/" + segment(baselines[0]["id"]))["bundle"],
    )
    page.goto("/schemata/" + segment(bam["id"]))
    page.visible(heading(bam["bundle"]["package"]["name"]))
    page.visible({"text": bam["content_digest"]})
    page.visible({"text": bam["authority_ids"][0]})
    page.visible({"role": "link", "name": bam["source_repository"], "exact": False})
    checks = source_checks(fixture)
    page.goto("/processes/new")
    page.fill(label("Name"), "Shared quality workflow")
    page.fill(label("Purpose"), "Measure the received specimen · Größe 測定")
    page.fill(label("Workspace identifier"), client.get("/entities/spaces")["items"][0]["id"])
    page.select(label("Metadata model release"), value=quality["id"])
    page.click(button("Pin selected release"))
    page.click(button("Add workflow node"))
    page.fill(label("Node title"), "Measure specimen")
    page.fill(label("Type search"), "QUALITY_SPECIMEN")
    page.select(label("Metadata type"), index=1)
    page.click(button("Add output"))
    assert page.checked(label("Require QUALITY_SCORE")) and page.disabled(
        label("Require QUALITY_SCORE")
    )
    page.click(label("Require QUALITY_STAGE"))
    page.click(button("Save draft"))
    page.visible({"text": "Draft saved."})
    identity = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
    page.click(button("Publish process"))
    page.visible({"text": "Process published."})
    published = client.get("/processes/" + segment(identity))
    binding = {
        "schema_release_id": quality["id"],
        "kind": "objects",
        "type_code": "QUALITY_SPECIMEN",
    }
    assert published["state"] == "published"
    assert published["steps"][0]["outputs"] == [binding]
    assert published["steps"][0]["required_properties"] == [
        {"type": binding, "property_code": "QUALITY_STAGE"}
    ]
    page.fill(label("Purpose"), "Revised local workflow purpose")
    page.click(button("Save draft"))
    page.visible({"text": "Draft saved."})
    assert source_checks(fixture) == checks
    pending = client.proposal(quality)
    body = process_draft(client, quality)
    body["proposal_ids"] = [pending["id"]]
    draft = client.submit("POST", "/processes", body)
    page.goto("/processes/" + segment(draft["id"]))
    assert page.disabled(button("Publish process"))
    assert blocked_preview(client, pending) == 422
    historical = client.get(
        "/processes/" + segment(identity) + "/revisions/" + segment(published["revision"])
    )
    update_quality_catalog(fixture, client, quality)
    connected.rebind()
    page.goto("/processes/" + segment(identity))
    page.contains({"role": "region", "name": "Pinned metadata models"}, "1.0.0")
    page.contains(label("Metadata model release"), "1.0.1")
    assert (
        client.get(
            "/processes/" + segment(identity) + "/revisions/" + segment(published["revision"])
        )
        == historical
    )
    withdrawal = withdrawn_process(fixture, client, page, entries, quality)
    page.screenshot(fixture.root / "catalog-processes.png")
    return {
        "supplied_catalog_visible": True,
        "source_authority_visible": True,
        "node_bindings_visible": True,
        "workflow_only_change_needs_no_source_approval": True,
        "withdrawn_release_keeps_published_process_usable": True,
        "pending_dependency_blocks_publication": True,
        "catalog_update_preserves_pins": True,
        "model_preparation_steps": [],
        "withdrawal": withdrawal,
        "published_bindings": published["steps"][0],
    }
