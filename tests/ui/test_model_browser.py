"""T077 real shared UI against controlled activation and native-revision observations."""

import copy
import json
from pathlib import Path

import pytest
import test_browser
from browser_catalog import Catalog
from browser_models import Models
from browser_proposals import Proposals
from playwright.sync_api import expect
from test_browser import application, problem, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration
ACTIVATED = "Metadata activation completed and its application history was recorded."


def start(page, state):
    state.catalog = Catalog()
    state.models = Models(state.catalog.release["bundle"])
    sign_in(page, state)
    page.get_by_role("link", name="Metadata status", exact=True).click()
    expect(page.get_by_role("heading", name="No activated models to show")).to_be_visible()
    page.get_by_role("link", name="Create activation preview", exact=True).click()
    page.get_by_label("Exact source", exact=True).select_option("0")


def create(page):
    page.get_by_role("button", name="Create preview", exact=True).click()
    page.get_by_role("link", name="Inspect this activation preview").click()
    expect(page.get_by_role("heading", name="Activation preview", exact=True)).to_be_visible()


def test_preview_impacts_activate_only_after_completion_and_inspect_history(bundle, page):
    with application(bundle) as state:
        start(page, state)
        create(page)
        m = state.models
        assert m.requests[0]["body"] == {
            "source": {"kind": "catalog_release", "schema_release_id": "fixture-release"},
            "expected_model_revision": "native:fixture:1",
        }
        expect(page.locator(".model-changes tbody tr")).to_have_count(25)
        page.get_by_role("button", name="Next changes", exact=True).click()
        expect(page.locator(".model-changes tbody tr").first).to_contain_text("TYPE_025")
        page.get_by_role("button", name="Next changes", exact=True).click()
        expect(page.locator(".model-changes tbody tr")).to_have_count(5)
        page.get_by_label("Search changes").fill("TYPE_054")
        expect(page.locator(".model-changes tbody tr")).to_have_count(1)
        expect(page.locator(".model-changes tbody tr")).to_contain_text("9007199254740993")
        assert "on:click" not in page.locator("main").inner_text()
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_text(ACTIVATED, exact=True)).to_be_visible()
        assert len(m.history) == 1 and m.model["model_revision"] == "native:fixture:2"
        assert m.requests[-1]["revision"] == '"preview:1"'
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        page.get_by_role("link", name="model-one", exact=True).click()
        expect(
            page.get_by_role("heading", name=m.bundle["package"]["id"], exact=True)
        ).to_be_visible()
        with page.expect_download() as downloaded:
            page.get_by_role("button", name="Export activated source bundle").click()
        assert json.loads(Path(downloaded.value.path()).read_text()) == m.bundle
        assert any(query.get("model_id") == ["model-one"] for _, query in m.reads)
        m.paged = True
        page.get_by_role("button", name="Refresh application history").click()
        page.get_by_role("button", name="Next applications").click()
        expect(page.get_by_role("button", name="Next applications")).to_be_disabled()
        assert any(query.get("cursor") == ["model-history/+ ü"] for _, query in m.reads)
        screenshot(page, "model-installed-history.png")
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")


def test_expired_stale_blocked_and_readonly_previews_cannot_activate(bundle, page):
    with application(bundle) as state:
        start(page, state)
        m = state.models
        m.blockers = [
            {
                "path": f"/definitions/object/X{i}",
                "code": "record_impact",
                "message": "Existing records require the old definition.",
            }
            for i in range(27)
        ]
        m.changes[0]["blocking"] = True
        create(page)
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        expect(page.locator(".model-blockers li")).to_have_count(25)
        page.get_by_role("button", name="Next blockers").click()
        expect(page.locator(".model-blockers li")).to_have_count(2)
        m.preview.update(blockers=[], can_apply=True)
        m.preview["changes"][0]["blocking"] = False
        m.preview["expires_at"] = "2000-01-01T00:00:00Z"
        page.get_by_role("button", name="Refresh preview and installation").click()
        expect(page.get_by_text("This preview has expired.", exact=False)).to_be_visible()
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        m.preview["expires_at"] = "2099-01-01T00:00:00Z"
        m.native_revision = "native:changed"
        page.get_by_role("button", name="Refresh preview and installation").click()
        expect(
            page.get_by_text("Native metadata changed after this preview.", exact=False)
        ).to_be_visible()
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        m.native_revision = m.preview["current_model_revision"]
        m.write_mode = "blocked"
        page.get_by_role("button", name="Refresh preview and installation").click()
        expect(
            page.get_by_text("Activation requires OpenMIS write ownership", exact=False)
        ).to_be_visible()
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        assert len(m.requests) == 1 and not m.history
        screenshot(page, "model-blocked-preview.png")


def test_uncertain_activation_retains_exact_key_and_pending_is_not_installed(bundle, page):
    with application(bundle) as state:
        start(page, state)
        create(page)
        m = state.models
        m.pending = True
        m.drop = True
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_role("button", name="Retry the same request")).to_be_visible()
        assert m.model is None and not m.history
        expect(page.get_by_text(ACTIVATED, exact=True)).to_have_count(0)
        m.drop = False
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_role("button", name="Refresh activation status")).to_be_visible()
        assert m.requests[-1] == m.requests[-2]
        expect(page.get_by_role("button", name="Refresh preview and installation")).to_be_disabled()
        m.complete()
        page.get_by_role("button", name="Refresh activation status").click()
        expect(page.get_by_text(ACTIVATED, exact=True)).to_be_visible()
        assert len(m.requests) == 3 and len(m.history) == 1


def test_failed_and_mismatched_application_results_never_claim_activation(bundle, page):
    with application(bundle) as state:
        start(page, state)
        create(page)
        m = state.models
        m.pending = True
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_role("button", name="Refresh activation status")).to_be_visible()
        m.receipts[m.last[0]].update(
            state="failed", cancellable=False, error=problem(422, "source_review_revoked")
        )
        page.get_by_role("button", name="Refresh activation status").click()
        expect(page.get_by_role("alert")).to_contain_text("Your edits are retained")
        assert not m.history
        expect(page.get_by_text(ACTIVATED, exact=True)).to_have_count(0)
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_role("button", name="Refresh activation status")).to_be_visible()
        key, value, _ = m.last
        value = copy.deepcopy(value)
        value["preview_id"] = "different-preview"
        m.receipts[key].update(
            state="completed",
            cancellable=False,
            result={"kind": "model_application", "value": value},
        )
        page.get_by_role("button", name="Refresh activation status").click()
        expect(page.get_by_role("alert")).to_contain_text("exact result is unavailable")
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        expect(page.get_by_text(ACTIVATED, exact=True)).to_have_count(0)
        assert not m.history


def test_proposal_selector_keeps_candidate_identity_and_unapproved_sources_disabled(bundle, page):
    with application(bundle) as state:
        state.catalog = Catalog()
        state.models = Models(state.catalog.release["bundle"])
        state.proposals = Proposals()
        p = state.proposals
        p.current = {
            "id": "proposal-source",
            "revision": "audit:8",
            "candidate_revision": "candidate:5",
            "candidate_digest": "a" * 64,
            "proposer_id": "actor",
            "authority_ids": ["fixture-source"],
            "state": "draft",
            "review_evidence": [],
            "title": "Reviewed addition",
            "rationale": "Controlled source fixture",
            "base_schema_release_ids": ["fixture-release"],
            "candidate_bundle": copy.deepcopy(state.catalog.release["bundle"]),
        }
        sign_in(page, state)
        page.goto(state.origin + "/model-previews/new")
        page.get_by_label("Source kind").select_option("proposal")
        expect(page.locator("#preview-source option[value='0']")).to_be_disabled()
        expect(page.get_by_role("button", name="Create preview", exact=True)).to_be_disabled()
        p.current["state"] = "approved"
        page.get_by_role("button", name="Refresh approved sources").click()
        expect(page.locator("#preview-source option[value='0']")).to_be_enabled()
        page.get_by_label("Exact source", exact=True).select_option("0")
        create(page)
        assert state.models.requests[0]["body"]["source"] == {
            "kind": "approved_proposal",
            "proposal_id": "proposal-source",
            "candidate_revision": "candidate:5",
        }
        state.models.reject = 422
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_role("alert")).to_be_visible()
        expect(page.get_by_text(ACTIVATED, exact=True)).to_have_count(0)
        assert not state.models.history


def test_read_errors_clear_preview_and_capabilities_gate_activation_pages(bundle, page):
    with application(bundle) as state:
        start(page, state)
        create(page)
        m = state.models
        m.read_status = 404
        page.get_by_role("button", name="Refresh preview and installation").click()
        expect(page.get_by_role("alert")).to_be_visible()
        expect(page.get_by_role("heading", name="Exact approved source")).to_have_count(0)
        expect(
            page.get_by_role("button", name="Activate this metadata model", exact=True)
        ).to_be_disabled()
        m.operations = []
        page.goto(state.origin + "/models")
        expect(page.get_by_role("heading", name="This page is unavailable")).to_be_visible()
        expect(page.get_by_role("link", name="Metadata status", exact=True)).to_have_count(0)
        assert len(m.requests) == 1
