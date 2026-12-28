"""Real WASM management screens, with explicitly controlled API observations."""

import threading

import pytest
import test_browser
from browser_management import Management
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page

pytestmark = pytest.mark.integration


def test_assessment_findings_profile_selection_and_handover_request(bundle, page):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    with application(bundle) as state:
        state.management = m = Management()
        sign_in(page, state)
        page.get_by_role("link", name="Compatibility", exact=True).click()
        expect(page.get_by_role("heading", name="Assessment incomplete")).to_be_visible()
        expect(page.get_by_text("Storage identity needs verification", exact=True)).to_be_visible()
        expect(page.get_by_role("button", name="Request handover")).to_be_disabled()
        screenshot(page, "assessment-incomplete.png")
        page.get_by_label("Assessment profile").focus()
        page.keyboard.press("Tab")
        expect(page.get_by_role("button", name="Run assessment")).to_be_focused()
        page.keyboard.press("Enter")
        expect(
            page.get_by_text(
                "The assessment report was recorded. Its findings determine compatibility; completing an assessment does not enable writes.",
                exact=True,
            )
        ).to_be_visible()
        assert m.requests[0]["body"] == {"profile_id": "fixture-profile", "include_storage": True}
        m.report.update(state="compatible", issues=[], certified_capabilities=["fixture_read_only"])
        page.get_by_role("link", name="View latest assessment").click()
        expect(
            page.get_by_role("heading", name="Compatible for the certified capabilities")
        ).to_be_visible()
        page.get_by_role("button", name="Request handover").click()
        expect(
            page.get_by_text(
                "The handover request was recorded. Follow the handover for verified checks and actual ownership activation.",
                exact=True,
            )
        ).to_be_visible()
        assert m.requests[-1]["body"] == {
            "target_family": "openmis",
            "expected_epoch": "1",
            "compatibility_report_id": "assessment-one",
        }
        page.get_by_role("link", name="View handover").click()
        expect(page.get_by_text("Handover blocked", exact=True)).to_be_visible()
        expect(page.get_by_text("OpenMIS active", exact=True)).to_have_count(0)
        screenshot(page, "handover-blocked.png")
        page.evaluate("document.documentElement.style.zoom = '2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
    assert not errors


def test_uncertain_note_retries_exact_request_despite_new_observation(bundle, page):
    with application(bundle) as state:
        state.management = m = Management()
        sign_in(page, state)
        page.goto(state.origin + "/handovers/transfer-one")
        expect(page.get_by_text("Handover blocked", exact=True)).to_be_visible()
        page.get_by_label("Observed result").fill("Operator recorded a local check")
        page.get_by_label("Evidence reference").fill("local:evidence-one")
        m.drop = True
        page.get_by_role("button", name="Save operator note").click()
        expect(page.get_by_role("button", name="Retry the same request")).to_be_visible()
        expect(page.get_by_label("Observed result")).to_be_disabled()
        expect(page.get_by_role("button", name="Request next operator step")).to_be_disabled()
        assert len(m.requests) == 1
        assert m.requests[0]["revision"] == '"handover:3"'
        m.handover["revision"] = "handover:5"
        page.get_by_role("button", name="Refresh handover").click()
        m.drop = False
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_role("link", name="View handover")).to_be_visible()
        assert len(m.requests) == 2 and m.requests[0] == m.requests[1]
        assert len(m.keys) == 1
        page.get_by_role("link", name="View handover").click()
        expect(page.get_by_text("Handover blocked", exact=True)).to_be_visible()
        expect(page.get_by_text("Pending", exact=True)).to_have_count(2)


def test_stale_rejection_preserves_note_and_verified_activation_ends_actions(bundle, page):
    with application(bundle) as state:
        state.management = m = Management()
        sign_in(page, state)
        page.goto(state.origin + "/handovers/transfer-one")
        page.get_by_label("Observed result").fill("Retain my note")
        page.get_by_label("Evidence reference").fill("local:revision-check")
        m.reject = 412
        page.get_by_role("button", name="Save operator note").click()
        expect(
            page.get_by_text("Refresh the current state before trying again.", exact=False)
        ).to_be_visible()
        expect(page.get_by_label("Observed result")).to_have_value("Retain my note")
        expect(page.get_by_role("button", name="Retry the same request")).to_have_count(0)
        m.handover.update(
            revision="handover:6",
            state="openmis_active",
            epoch="2",
            completed_checks=m.handover["required_checks"],
            blocking_reasons=[],
        )
        page.get_by_role("button", name="Refresh handover").click()
        expect(page.get_by_text("OpenMIS active", exact=True)).to_be_visible()
        expect(page.get_by_role("heading", name="Operator actions")).to_have_count(0)
        expect(page.get_by_text("Recorded", exact=True)).to_have_count(2)
        screenshot(page, "handover-active.png")


def test_unavailable_profile_permission_failure_and_late_report_after_logout(bundle, page):
    with application(bundle) as state:
        state.management = m = Management()
        m.profiles = []
        m.operations.remove("create_compatibility_assessment")
        m.read_status = 404
        sign_in(page, state)
        page.goto(state.origin + "/compatibility")
        expect(page.get_by_role("heading", name="No assessment recorded")).to_be_visible()
        expect(page.get_by_role("button", name="Run assessment")).to_have_count(0)
        m.read_status = 403
        page.get_by_role("button", name="Refresh assessment").click()
        expect(page.get_by_role("heading", name="Assessment unavailable")).to_be_visible()
        expect(page.get_by_role("button", name="Request handover")).to_have_count(0)
        m.read_status = None
        started, release = threading.Event(), threading.Event()
        m.delay = started, release
        page.get_by_role("button", name="Refresh assessment").click()
        assert started.wait(5)
        page.get_by_role("button", name="Sign out", exact=True).click()
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        release.set()
        m.delay = None
        expect(page.get_by_text("Storage identity needs verification", exact=True)).to_have_count(0)
