"""T075 shared editor: pinned source definitions, workflow bindings and exact saves."""

import copy
from urllib.parse import unquote, urlsplit

import pytest
import test_browser
from browser_catalog import Catalog
from browser_processes import Processes
from playwright.sync_api import expect
from test_browser import application, problem, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def new_editor(page, state):
    state.catalog = Catalog()
    state.processes = Processes()
    sign_in(page, state)
    page.get_by_role("link", name="Data models", exact=True).click()
    page.get_by_role("link", name="New data model").click()
    page.get_by_label("Name", exact=True).fill("Specimen assessment")
    page.get_by_label("Purpose", exact=True).fill("Inspect specimens and review results")
    page.get_by_label("Workspace identifier").fill("LAB")
    page.get_by_label("Metadata model release").select_option("fixture-release")
    page.get_by_role("button", name="Pin selected release").click()
    expect(page.get_by_text("Pinned releases", exact=True)).to_be_visible()
    page.get_by_role("button", name="Add workflow node").click()
    page.get_by_label("Node title").fill("Receive specimen")


def bind_specimen(page):
    page.get_by_label("Type search").fill("QUALITY_SPECIMEN")
    page.get_by_label("Metadata type", exact=True).select_option(index=1)
    page.get_by_role("button", name="Add output").click()
    expect(page.get_by_label("Require QUALITY_SCORE")).to_be_checked()
    expect(page.get_by_label("Require QUALITY_SCORE")).to_be_disabled()
    page.get_by_label("Require QUALITY_STAGE").check()


def test_steward_composes_nodes_without_changing_source_then_selects_history(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        c, p = state.catalog, state.processes
        source = copy.deepcopy(c.release)
        page.get_by_label("Instructions").fill("Record the received specimen and its score")
        page.get_by_label("Responsible role").fill("technician")
        page.get_by_role("button", name="Add role", exact=True).click()
        bind_specimen(page)
        page.get_by_role("button", name="Add workflow node").click()
        page.get_by_label("Node title").fill("Review result")
        page.get_by_label("Predecessor node").select_option(label="Receive specimen")
        page.get_by_role("button", name="Add predecessor").click()
        expect(page.get_by_text("This node has no metadata bindings.", exact=True)).to_be_visible()
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        draft = copy.deepcopy(p.current)
        assert draft["schema_release_ids"] == ["fixture-release"]
        assert len(draft["steps"]) == 2
        first, second = draft["steps"]
        assert first["responsible_roles"] == ["technician"]
        assert first["outputs"] == [
            {
                "schema_release_id": "fixture-release",
                "kind": "objects",
                "type_code": "QUALITY_SPECIMEN",
            }
        ]
        assert first["required_properties"][0]["property_code"] == "QUALITY_STAGE"
        assert second["depends_on"] == [first["id"]] and second["outputs"] == []
        page.get_by_role("button", name="Publish process", exact=True).click()
        expect(page.get_by_text("Process published.", exact=True)).to_be_visible()
        published = copy.deepcopy(p.current)
        page.get_by_label("Purpose", exact=True).fill("Revised local workflow purpose")
        expect(page.get_by_text("Process published.", exact=True)).to_have_count(0)
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        assert p.current["published_revision"] == published["revision"]
        page.get_by_label("Revision to inspect").fill(published["revision"])
        page.get_by_role("button", name="Inspect revision", exact=True).click()
        expect(page.get_by_text("Historical revision — read only", exact=True)).to_be_visible()
        expect(page.get_by_label("Purpose", exact=True)).to_have_value(published["purpose"])
        expect(page.get_by_role("button", name="Save draft", exact=True)).to_have_count(0)
        assert p.history[published["revision"]] == published
        assert c.release == source
        screenshot(page, "process-published-history.png")
        page.evaluate("document.documentElement.style.zoom = '2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")


def test_unknown_save_retries_exact_intent_and_pending_is_not_success(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        p = state.processes
        p.drop = True
        p.pending = True
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_role("button", name="Retry the same request")).to_be_visible()
        expect(page.get_by_label("Node title")).to_have_value("Receive specimen")
        expect(page.get_by_label("Name", exact=True)).to_be_disabled()
        p.drop = False
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_have_count(0)
        assert p.requests[0] == p.requests[1]
        p.complete()
        page.get_by_role("button", name="Refresh save status").click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        expect(page.get_by_label("Node title")).to_have_value("Receive specimen")
        assert len(p.requests) == 2


def test_validation_failed_receipt_and_pending_bindings_remain_visible(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        bind_specimen(page)
        p = state.processes
        page.get_by_label("Name", exact=True).fill("")
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_role("alert")).to_contain_text("Give this data model a name")
        assert not p.requests
        expect(page.get_by_label("Node title")).to_have_value("Receive specimen")
        page.get_by_label("Name", exact=True).fill("Retained workflow")
        page.get_by_label("Instructions").focus()
        page.keyboard.type("Keep these instructions")
        page.keyboard.press("Tab")
        expect(page.get_by_label("Responsible role")).to_be_focused()
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        assert unquote(urlsplit(page.url).path) == "/processes/process-one"
        page.get_by_label("Instructions").fill("Retain edits after a failed operation")
        p.pending = True
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_role("button", name="Refresh save status")).to_be_visible()
        key, _ = p.last
        p.receipts[key].update(
            state="failed", cancellable=False, error=problem(409, "validation_failed")
        )
        page.get_by_role("button", name="Refresh save status").click()
        expect(page.get_by_role("alert")).to_contain_text("Your edits are retained")
        expect(page.get_by_label("Instructions")).to_have_value(
            "Retain edits after a failed operation"
        )
        expect(page.get_by_label("Name", exact=True)).to_be_enabled()
        assert p.current["steps"][0]["instructions"] == "Keep these instructions"
        # A controlled pending-proposal draft can reference an addition absent from
        # the approved base. The UI must display and preserve that exact reference.
        p.current["proposal_ids"] = ["pending-proposal"]
        reference = copy.deepcopy(p.current["steps"][0]["required_properties"][0])
        reference["property_code"] = "PENDING_NEW_FIELD"
        p.current["steps"][0]["required_properties"].append(reference)
        page.reload()
        expect(
            page.get_by_text("PENDING_NEW_FIELD · QUALITY_SPECIMEN", exact=False)
        ).to_be_visible()
        expect(page.get_by_role("button", name="Publish process", exact=True)).to_be_disabled()
        expect(
            page.get_by_role("button", name="Remove requirement PENDING_NEW_FIELD")
        ).to_be_visible()


def test_rejections_retain_edits_and_catalog_refresh_keeps_pinned_revision(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        bind_specimen(page)
        p, c = state.processes, state.catalog
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        page.get_by_label("Instructions").fill("Do not lose this edit")
        p.reject = 412
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_role("alert")).to_be_visible()
        expect(page.get_by_label("Instructions")).to_have_value("Do not lose this edit")
        expect(page.get_by_label("Name", exact=True)).to_be_enabled()
        upgraded = copy.deepcopy(c.entry)
        upgraded.update(id="new-release", version="2.0.0")
        c.entries = [upgraded]
        page.get_by_role("button", name="Refresh available releases").click()
        expect(page.get_by_label("Metadata model release")).to_contain_text("2.0.0")
        expect(page.get_by_role("region", name="Pinned metadata models")).to_contain_text("1.0.0")
        p.reject = None
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        assert p.current["schema_release_ids"] == ["fixture-release"]
        assert p.current["steps"][0]["instructions"] == "Do not lose this edit"
        page.get_by_role("button", name="Add workflow node").click()
        page.get_by_label("Node title").fill("Next node")
        page.get_by_label("Predecessor node").select_option(label="Receive specimen")
        page.get_by_role("button", name="Add predecessor").click()
        page.get_by_role("button", name="Receive specimen", exact=True).click()
        expect(
            page.get_by_label("Predecessor node").locator("option", has_text="Next node")
        ).to_be_disabled()
