"""Rehearse stewardship through the same browser and catalog as the task cards."""

import json
from urllib.parse import unquote, urlsplit

import usability_materials as kit
from acceptance_checks import require
from governance_browser import browser
from governance_cases import DEFINITIONS, sha
from governance_http import segment
from native_fixture import digest
from playwright.sync_api import expect


def active_model(fixture, admin):
    tables = fixture.preserve()["research_content"]["openbis_prod"]
    return sha(
        {
            "revision": admin.get("/capabilities")["model_revision"],
            "definitions": {name: tables[name] for name in DEFINITIONS},
        }
    )


def click(page, label):
    page.get_by_role("button", name=label, exact=True).click()


def current(page, admin, collection):
    identity = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
    return admin.get("/" + collection + "/" + segment(identity))


def bind(page, code, role):
    page.get_by_label("Type search").fill(code)
    page.get_by_label("Metadata type", exact=True).select_option(index=1)
    click(page, "Add " + role)


def publish(b, admin, release, space):
    page = b.page
    b.goto("/processes/new")
    page.get_by_label("Name", exact=True).fill("Microscopy survey")
    page.get_by_label("Purpose", exact=True).fill("Collect and assemble microscopy images")
    page.get_by_label("Workspace identifier").fill(space)
    page.get_by_label("Metadata model release").select_option(release)
    click(page, "Pin selected release")
    for index, (owner, field, _, _) in enumerate(kit.BINDINGS):
        click(page, "Add workflow node")
        if index:
            page.get_by_label("Predecessor node").select_option(index=1)
            click(page, "Add predecessor")
            bind(page, kit.BINDINGS[0][0], "input")
        page.get_by_label("Node title").fill(["Acquire image", "Assemble image series"][index])
        page.get_by_label("Responsible role").fill("researcher")
        click(page, "Add role")
        bind(page, owner, "output")
        page.get_by_label("Require " + field, exact=True).check()
    click(page, "Save draft")
    expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
    click(page, "Publish process")
    expect(page.get_by_text("Process published.", exact=True)).to_be_visible()
    process = current(page, admin, "processes")
    kit.verify_process(process, space, release)
    return process


def propose(b, admin, release, destination):
    page = b.page
    b.goto("/schema-proposals/new")
    page.get_by_label("Title", exact=True).fill("Specimen mount note")
    page.get_by_label("Rationale", exact=True).fill(
        "Document the specimen mount so other researchers can reproduce the imaging setup."
    )
    page.get_by_label("Base metadata model", exact=True).select_option(release)
    click(page, "Use this baseline")
    page.get_by_label("New definition code").fill(kit.NEW_PROPERTY)
    page.get_by_label("New definition label").fill("Specimen mount note")
    page.get_by_label("Search Declaring type", exact=True).fill(kit.BINDINGS[0][0])
    page.get_by_label("Declaring type", exact=True).select_option(index=1)
    click(page, "Add to candidate")
    expect(
        page.get_by_text(kit.NEW_PROPERTY + " added to this inactive candidate.")
    ).to_be_visible()
    click(page, "Save metadata proposal")
    expect(
        page.get_by_text("Metadata proposal saved. Its definitions remain inactive.", exact=True)
    ).to_be_visible()
    proposal = current(page, admin, "schema-proposals")
    with page.expect_download() as downloaded:
        click(page, "Download review package")
    downloaded.value.save_as(destination)
    kit.verify_package(proposal, json.loads(destination.read_bytes()), release)
    return proposal["revision"]


def rehearse(fixture, admin, release, space):
    before = active_model(fixture, admin)
    destination = fixture.root / "browser-review-package.json"
    with browser(fixture) as b:
        process = publish(b, admin, release, space)
        revision = propose(b, admin, release, destination)
        b.report()
    after = active_model(fixture, admin)
    require(before == after, "Active metadata changed during the steward rehearsal")
    return {
        "published_process": process,
        "proposal_revision": revision,
        "review_package_sha256": digest(destination),
        "active_model_before_sha256": before,
        "active_model_after_sha256": after,
    }
