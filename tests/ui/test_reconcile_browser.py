"""Explicit reconciliation and revoked-access behavior in the real WASM UI."""

import pytest
import test_browser
from browser_reconcile import Reconciliation
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration
SCORE = "Measurement score · Größe 測定"


def start(page, state):
    state.record_forms = Reconciliation()
    sign_in(page, state)
    page.goto(state.origin + "/records/objects/id/OWNER/edit")
    expect(page.get_by_label(SCORE, exact=True)).to_have_value("7")
    return state.record_forms


def test_reload_requires_choices_and_preserves_other_researcher_changes(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        page.get_by_label(SCORE, exact=True).fill("8")
        fixture.advance()
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_label(SCORE, exact=True)).to_have_value("8")
        expect(page.get_by_role("button", name="Save record", exact=True)).to_be_disabled()
        assert len(fixture.requests) == 1
        page.get_by_role("button", name="Reload and compare", exact=True).click()
        review = page.locator(".record-reconciliation")
        expect(review).to_contain_text("9007199254740993")
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        screenshot(page, "record-reconciliation.png")
        expect(review.get_by_role("button", name="Continue with reviewed values")).to_be_disabled()
        assert len(fixture.requests) == 1
        review.get_by_label("Keep my input for " + SCORE, exact=True).focus()
        page.keyboard.press("Space")
        review.get_by_role("button", name="Continue with reviewed values").focus()
        page.keyboard.press("Enter")
        expect(page.get_by_label(SCORE, exact=True)).to_have_value("8")
        expect(page.get_by_label("NOTES", exact=True)).to_have_value("other researcher note")
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        before, after = fixture.requests
        assert before["key"] != after["key"]
        assert after["revision"] == '"record:newer"'
        assert after["body"] == {"properties": {"QUALITY_SCORE": {"kind": "integer", "value": "8"}}}
        assert (
            fixture.records[("objects", "OWNER")]["properties"]["NOTES"]["value"]
            == "other researcher note"
        )


def test_reload_discards_newly_hidden_field_inputs(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        page.get_by_label(SCORE, exact=True).fill("8")
        page.get_by_label("NOTES", exact=True).fill("newly restricted local note")
        fixture.advance(hidden=True)
        page.get_by_role("button", name="Save record", exact=True).click()
        page.get_by_role("button", name="Reload and compare", exact=True).click()
        review = page.locator(".record-reconciliation")
        expect(review).to_be_visible()
        expect(page.get_by_text("newly restricted local note", exact=False)).to_have_count(0)
        expect(review).to_contain_text("Some inputs could not be retained")
        review.get_by_label("Use latest value for " + SCORE, exact=True).check()
        review.get_by_role("button", name="Continue with reviewed values").click()
        expect(page.get_by_label(SCORE, exact=True)).to_have_value("9007199254740993")
        expect(page.get_by_label("NOTES", exact=True)).to_have_count(0)
        assert len(fixture.requests) == 1


@pytest.mark.parametrize("during_poll", [False, True])
def test_revocation_removes_editor_and_does_not_offer_reconciliation(bundle, page, during_poll):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    with application(bundle) as state:
        fixture = start(page, state)
        page.get_by_label("NOTES", exact=True).fill("restricted private draft")
        if during_poll:
            fixture.pending = True
        else:
            fixture.denied = True
        page.get_by_role("button", name="Save record", exact=True).click()
        if during_poll:
            expect(page.get_by_role("button", name="Refresh save status")).to_be_visible()
            fixture.denied = True
            fixture.operation_denied = True
        expect(page.get_by_label("NOTES", exact=True)).to_have_count(0)
        expect(page.get_by_text("restricted private draft", exact=False)).to_have_count(0)
        expect(page.get_by_role("button", name="Reload and compare", exact=True)).to_have_count(0)
        expect(page.get_by_role("button", name="Save record", exact=True)).to_have_count(0)
        expect(page.get_by_role("alert")).to_be_visible()
        assert page.evaluate("Object.keys(localStorage)") == []
        assert page.evaluate("Object.keys(sessionStorage)") == []
        assert len(fixture.requests) == 1
        assert (
            fixture.records[("objects", "OWNER")]["properties"]["NOTES"]["value"] == "original note"
        )
        assert not errors


def test_workspace_reconciliation_keeps_current_location_until_explicitly_changed(bundle, page):
    from browser_record_forms import entity

    with application(bundle) as state:
        fixture = Reconciliation()
        fixture.records[("spaces", "OTHER")] = entity("spaces", "OTHER")
        project = entity("projects", "PROJECT")
        project["description"] = "original description"
        fixture.records[("projects", "PROJECT")] = project
        state.record_forms = fixture
        sign_in(page, state)
        page.goto(state.origin + "/records/projects/id/PROJECT/edit")
        page.get_by_label("Description", exact=True).fill("local description")
        project["revision"] = "project:newer"
        project["description"] = "other researcher description"
        project["placement"]["parent_id"] = "OTHER"
        page.get_by_role("button", name="Save workspace", exact=True).click()
        expect(page.get_by_role("button", name="Save workspace", exact=True)).to_be_disabled()
        page.get_by_role("button", name="Reload and compare", exact=True).click()
        expect(page.locator(".record-reconciliation")).to_contain_text(
            "other researcher description"
        )
        page.get_by_label("Keep my input for Description", exact=True).check()
        page.get_by_role("button", name="Continue with reviewed values").click()
        expect(page.get_by_label("Description", exact=True)).to_have_value("local description")
        expect(page.get_by_label("Accessible destination", exact=True)).to_have_value("OTHER")
        page.get_by_role("button", name="Save workspace", exact=True).click()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        assert fixture.requests[-1]["revision"] == '"project:newer"'
        assert fixture.requests[-1]["body"] == {"description": "local description"}
        assert fixture.requests[-1]["key"] != fixture.requests[-2]["key"]


def test_reload_failure_keeps_inputs_hidden_until_successful_revalidation(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        page.get_by_label(SCORE, exact=True).fill("8")
        fixture.advance()
        page.get_by_role("button", name="Save record", exact=True).click()
        fixture.fail_read = True
        page.get_by_role("button", name="Reload and compare", exact=True).click()
        expect(page.get_by_label(SCORE, exact=True)).to_have_count(0)
        page.get_by_role("button", name="Retry reload and comparison", exact=True).click()
        review = page.locator(".record-reconciliation")
        expect(review).to_contain_text("9007199254740993")
        review.get_by_label("Keep my input for " + SCORE, exact=True).check()
        review.get_by_role("button", name="Continue with reviewed values").click()
        expect(page.get_by_label(SCORE, exact=True)).to_have_value("8")
        assert len(fixture.requests) == 1


def test_late_reload_cannot_restore_an_editor_after_logout(bundle, page):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    with application(bundle) as state:
        fixture = start(page, state)
        page.get_by_label(SCORE, exact=True).fill("8")
        fixture.advance()
        page.get_by_role("button", name="Save record", exact=True).click()
        fixture.block_read = True
        page.get_by_role("button", name="Reload and compare", exact=True).click()
        assert fixture.read_started.wait(3)
        try:
            page.get_by_role("button", name="Sign out", exact=True).click()
            expect(
                page.get_by_role("heading", name="Sign in to your workspace", exact=True)
            ).to_be_visible()
        finally:
            fixture.release_read.set()
        page.wait_for_timeout(300)
        expect(page.get_by_label(SCORE, exact=True)).to_have_count(0)
        expect(page.locator(".record-reconciliation")).to_have_count(0)
        assert not errors
