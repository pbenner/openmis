"""Browser lifecycle/history behavior; native collaboration acceptance remains separate."""

import copy

import pytest
import test_browser
from browser_collaboration import Collaboration
from playwright.sync_api import expect
from test_browser import application, problem, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def start(page, state):
    state.record_forms = Collaboration()
    sign_in(page, state)
    page.goto(state.origin + "/records/objects/id/OWNER")
    expect(page.get_by_role("heading", name="Record lifecycle")).to_be_visible()
    return state.record_forms


def confirm(page):
    page.get_by_label(
        "I have reviewed the consequences for this record and its related records.", exact=True
    ).check()


def test_native_intervals_display_values_paging_and_revoked_history(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        history = page.locator(".file-history")
        expect(history).to_contain_text("Native property interval")
        expect(history).to_contain_text("9007199254740993")
        expect(history).to_contain_text("null")
        expect(history).to_contain_text("Actor not recorded")
        expect(history).to_contain_text("No end recorded")
        expect(history).not_to_contain_text("Before:")
        expect(history).not_to_contain_text("After:")
        history.get_by_role("button", name="Next history entries").click()
        expect(history).to_contain_text("Earlier preserved value")
        expect(history).to_contain_text("earlier-researcher")
        fixture.deny_history = True
        history.get_by_role("button", name="Refresh record history").click()
        expect(page.get_by_role("alert")).to_be_visible()
        expect(history).to_have_count(0)
        expect(page.get_by_text("Earlier preserved value", exact=False)).to_have_count(0)
        expect(page.get_by_text("9007199254740993", exact=False)).to_have_count(0)


def test_confirmed_lifecycle_waits_for_completion_replays_and_keeps_history(bundle, page):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    with application(bundle) as state:
        fixture = start(page, state)
        original = copy.deepcopy(fixture.history)
        fixture.pending = True
        fixture.drop = True
        button = page.get_by_role("button", name="Delete record", exact=True)
        expect(button).to_be_disabled()
        expect(page.locator(".record-lifecycle")).to_contain_text("native deletion batch")
        confirm(page)
        button.click()
        page.get_by_role("button", name="Retry the same request", exact=True).click()
        expect(button).to_be_disabled()
        expect(page.get_by_text("Record moved to trash.", exact=False)).to_have_count(0)
        assert fixture.lifecycle_effects == 0
        assert fixture.requests[-1] == fixture.requests[-2]
        fixture.finish_lifecycle()
        expect(page.get_by_text("Record moved to trash.", exact=False)).to_be_visible()
        restore = page.get_by_role("button", name="Restore record", exact=True)
        expect(restore).to_be_disabled()
        expect(page.locator(".record-lifecycle")).to_contain_text("original locations")
        fixture.pending = False
        confirm(page)
        restore.click()
        expect(page.get_by_text("Record restored.", exact=False)).to_be_visible()
        expect(page.get_by_role("button", name="Delete record", exact=True)).to_be_disabled()
        assert fixture.lifecycle_effects == 2
        assert fixture.history == original
        assert fixture.requests[-1]["revision"] == '"record:2"'
        assert fixture.requests[-1]["key"] != fixture.requests[-2]["key"]
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        screenshot(page, "collaboration-lifecycle.png")
        assert errors == []


def test_failed_operation_never_reports_lifecycle_success(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        before = copy.deepcopy(fixture.records)
        fixture.pending = True
        confirm(page)
        page.get_by_role("button", name="Delete record", exact=True).click()
        expect(page.get_by_role("button", name="Refresh lifecycle status")).to_be_visible()
        fixture.finish_lifecycle(rejected=403)
        expect(page.get_by_role("alert")).to_be_visible()
        expect(page.get_by_role("heading", name="Record history")).to_have_count(0)
        expect(page.get_by_role("heading", name="Record lifecycle")).to_have_count(0)
        expect(page.get_by_text("Record moved to trash.", exact=False)).to_have_count(0)
        assert fixture.lifecycle_effects == 0
        assert fixture.records == before


def test_temporary_lifecycle_status_error_refreshes_without_repeating_the_mutation(bundle, page):
    with application(bundle) as state:
        fixture = start(page, state)
        fixture.pending = True
        failure = problem(503, "operation_unavailable")
        failure["detail"] = "Operation status is temporarily unavailable."
        route = "**/api/v1/operations/*"
        page.route(route, lambda request: request.fulfill(status=503, json=failure))
        confirm(page)
        page.get_by_role("button", name="Delete record", exact=True).click()
        expect(page.get_by_role("alert")).to_contain_text(
            "The save is still unresolved; refresh its status."
        )
        expect(page.get_by_text("Record moved to trash.", exact=False)).to_have_count(0)
        assert len(fixture.requests) == 1 and fixture.lifecycle_effects == 0
        fixture.finish_lifecycle()
        page.unroute(route)
        page.get_by_role("button", name="Refresh lifecycle status", exact=True).click()
        expect(page.get_by_text("Record moved to trash.", exact=False)).to_be_visible()
        assert len(fixture.requests) == 1 and fixture.lifecycle_effects == 1
