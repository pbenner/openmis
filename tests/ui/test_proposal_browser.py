"""T076 actual WASM UI: inactive candidates, exact receipts and source evidence."""

import copy
import hashlib
import json
import os
from pathlib import Path
from urllib.parse import unquote, urlsplit

import pytest
import test_browser
from browser_catalog import Catalog
from browser_proposals import Proposals
from playwright.sync_api import expect
from test_browser import application, problem, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration
SAVED = "Metadata proposal saved. Its definitions remain inactive."


def new_editor(page, state, source=None):
    state.catalog = Catalog(source)
    state.proposals = Proposals()
    sign_in(page, state)
    page.get_by_role("link", name="Metadata proposals", exact=True).click()
    page.get_by_role("link", name="New metadata proposal").click()
    page.get_by_label("Title", exact=True).fill("Extend laboratory metadata")
    page.get_by_label("Rationale", exact=True).fill("Record additional specimen context")
    page.get_by_label("Base metadata model", exact=True).select_option("fixture-release")
    page.get_by_role("button", name="Use this baseline").click()
    expect(page.get_by_role("heading", name="Candidate definitions")).to_be_visible(timeout=60000)


def add_property(page, owner="QUALITY_SPECIMEN"):
    page.get_by_label("New definition code").fill("EXTRA_CONTEXT")
    page.get_by_label("New definition label").fill("Extra context")
    page.get_by_label("New definition description").fill("Record laboratory context")
    page.get_by_label("Search Declaring type", exact=True).fill(owner)
    page.get_by_label("Declaring type", exact=True).select_option(index=1)
    page.get_by_label("New property is required").check()
    page.get_by_role("button", name="Add to candidate", exact=True).click()
    expect(
        page.get_by_text("EXTRA_CONTEXT added to this inactive candidate.", exact=False)
    ).to_be_visible()


def save(page):
    page.get_by_role("button", name="Save metadata proposal", exact=True).click()
    expect(page.get_by_text(SAVED, exact=True)).to_be_visible(timeout=120000)


def test_extensions_download_exact_package_and_authority_evidence_with_history(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        original = copy.deepcopy(state.catalog.release)
        add_property(page)
        page.get_by_label("Definition to add").select_option("vocabulary")
        page.get_by_label("New definition code").fill("LOCAL_STAGES")
        page.get_by_role("button", name="Add to candidate", exact=True).click()
        page.get_by_label("Definition to add").select_option("term")
        page.get_by_label("New definition code").fill("ARRIVED")
        page.get_by_label("New definition label").fill("Arrived")
        page.get_by_label("Search Vocabulary", exact=True).fill("LOCAL_STAGES")
        page.get_by_label("Vocabulary", exact=True).select_option(index=1)
        page.get_by_role("button", name="Add to candidate", exact=True).click()
        save(page)
        p = state.proposals
        assert unquote(urlsplit(page.url).path) == "/schema-proposals/proposal-one"
        assert p.current["candidate_bundle"]["inventory"]["method"] == "proposed-declarative-source"
        assert p.current["candidate_bundle"]["provenance"] == original["bundle"]["provenance"]
        assert state.catalog.release == original
        for authority in p.current["authority_ids"]:
            expect(page.get_by_text(authority, exact=True)).to_be_visible()
        with page.expect_download() as downloaded:
            page.get_by_role("button", name="Download review package").click()
        download = downloaded.value
        assert download.suggested_filename == "openmis-schema-review-package.json"
        assert json.loads(Path(download.path()).read_text()) == p.package
        assert p.package["contribution_artifact"] == p.current["candidate_bundle"]
        page.get_by_label("Source review links (one per line)").fill(
            "https://example.invalid/source/pull/42"
        )
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(page.get_by_text("Source-approved", exact=True)).to_be_visible()
        expect(
            page.locator(".review-evidence article p").filter(has_text="· Verified")
        ).to_have_count(2)
        approved = copy.deepcopy(p.current)
        assert p.requests[-1]["body"] == {
            "candidate_revision": approved["candidate_revision"],
            "evidence_uris": ["https://example.invalid/source/pull/42"],
        }
        page.get_by_label("Title", exact=True).fill("Clarify the purpose")
        expect(page.get_by_role("button", name="Check source review", exact=True)).to_be_disabled()
        save(page)
        assert p.current["candidate_revision"] == approved["candidate_revision"]
        page.get_by_label("Definition category").select_option("propertyDefinitions")
        page.get_by_label("Search candidate definitions").fill("EXTRA_CONTEXT")
        page.locator(".candidate-definitions button").click()
        page.get_by_label("Definition label", exact=True).fill("Updated context")
        expect(
            page.get_by_role("button", name="Save metadata proposal", exact=True)
        ).to_be_disabled()
        expect(page.get_by_label("Definition category")).to_be_disabled()
        page.get_by_role("button", name="Discard definition edit").click()
        expect(page.get_by_label("Definition label", exact=True)).to_have_value("Extra context")
        page.get_by_label("Definition label", exact=True).fill("Updated context")
        page.get_by_role("button", name="Apply definition edit").click()
        save(page)
        assert p.current["candidate_revision"] != approved["candidate_revision"]
        assert p.current["state"] == "draft" and not p.current["review_evidence"]
        page.get_by_label("Audit revision to inspect").fill(approved["revision"])
        page.get_by_role("button", name="Inspect proposal revision", exact=True).click()
        expect(
            page.get_by_text("Historical audit revision — read only", exact=True)
        ).to_be_visible()
        expect(page.get_by_label("Title", exact=True)).to_be_disabled()
        expect(page.get_by_role("button", name="Save metadata proposal", exact=True)).to_have_count(
            0
        )
        expect(page.get_by_role("button", name="Check source review", exact=True)).to_have_count(0)
        screenshot(page, "proposal-history.png")
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")


def test_unknown_retry_pending_and_failed_receipts_preserve_candidate(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        add_property(page)
        p = state.proposals
        page.get_by_label("New definition code").fill("FIELD_STILL_BEING_DRAFTED")
        p.pending = True
        p.drop = True
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("button", name="Retry the same request")).to_be_visible()
        expect(page.get_by_label("Title", exact=True)).to_be_disabled()
        expect(page.get_by_label("New definition code")).to_have_value("FIELD_STILL_BEING_DRAFTED")
        p.drop = False
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_role("button", name="Refresh save status")).to_be_visible()
        assert p.requests[0] == p.requests[1]
        expect(page.get_by_text(SAVED, exact=True)).to_have_count(0)
        p.complete()
        page.get_by_role("button", name="Refresh save status").click()
        expect(page.get_by_text(SAVED, exact=True)).to_be_visible()
        page.get_by_label("Rationale", exact=True).fill("Keep this edit after a failed receipt")
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("button", name="Refresh save status")).to_be_visible()
        p.receipts[p.last[0]].update(
            state="failed", cancellable=False, error=problem(409, "candidate_conflict")
        )
        page.get_by_role("button", name="Refresh save status").click()
        expect(page.get_by_role("alert")).to_contain_text("Your edits are retained")
        expect(page.get_by_label("Rationale", exact=True)).to_have_value(
            "Keep this edit after a failed receipt"
        )
        p.reject = 412
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("alert")).to_contain_text("For a revision conflict")
        expect(page.get_by_label("Title", exact=True)).to_be_enabled()
        expect(page.get_by_label("New definition code")).to_have_value("FIELD_STILL_BEING_DRAFTED")


def test_unavailable_source_review_and_stale_package_do_not_imply_approval(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        save(page)
        p = state.proposals
        p.verification = "unavailable"
        page.get_by_label("Source review links (one per line)").fill(
            "https://example.invalid/source/pull/42"
        )
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(
            page.locator(".review-evidence article p").filter(has_text="· Verification unavailable")
        ).to_have_count(2)
        expect(page.get_by_text("Source-approved", exact=True)).to_have_count(0)
        p.verification = "verified"
        p.decision = "changes_requested"
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(page.locator(".proposal-review .status-pill")).to_have_text("Changes requested")
        p.package_stale = True
        page.get_by_role("button", name="Download review package").click()
        expect(page.get_by_role("alert")).to_contain_text("proposal changed on the server")
        assert all("approve" not in request["route"] for request in p.requests)
        screenshot(page, "proposal-changes-requested.png")


def test_full_pinned_bam_candidate_preserved_and_large_review_package_downloaded(bundle, page):
    path = Path(os.environ["OPENMIS_BAM_PREPARED_BUNDLE"])
    assert path.is_absolute()
    assert (
        hashlib.sha256(path.read_bytes()).hexdigest()
        == "0c1830e7b027503bdc6f993344f54df2f1bdd925b8cf609672facdbc0ed9b93e"
    )
    with application(bundle) as state:
        new_editor(page, state, path)
        expect(page.locator(".candidate-definitions button")).to_have_count(25)
        first = page.locator(".candidate-definitions button").first.inner_text()
        page.get_by_role("button", name="Next definitions", exact=True).click()
        assert page.locator(".candidate-definitions button").first.inner_text() != first
        page.get_by_role("button", name="Previous definitions", exact=True).click()
        expect(page.locator(".candidate-definitions button").first).to_have_text(first)
        assert "on:click" not in page.locator("main").inner_text()
        original = copy.deepcopy(state.catalog.release["bundle"])
        owner = original["definitions"]["entityTypes"][0]["ref"]["code"]
        add_property(page, owner)
        save(page)
        p = state.proposals
        candidate = p.current["candidate_bundle"]
        for category, definitions in original["definitions"].items():
            if category == "entityTypes":
                for original_type, edited_type in zip(
                    definitions, candidate["definitions"][category], strict=True
                ):
                    for field in original_type.keys() - {"ancestry"}:
                        assert original_type[field] == edited_type[field]
            else:
                assert candidate["definitions"][category][: len(definitions)] == definitions
        assert candidate["provenance"] == original["provenance"]
        with page.expect_download(timeout=120000) as downloaded:
            page.get_by_role("button", name="Download review package").click()
        artifact = json.loads(Path(downloaded.value.path()).read_text())
        assert artifact["contribution_artifact"] == candidate
        assert len(json.dumps(artifact)) > 8 * 1024 * 1024
        screenshot(page, "proposal-full-bam.png")


def test_read_errors_capability_gates_and_escaped_review_evidence(bundle, page):
    with application(bundle) as state:
        new_editor(page, state)
        save(page)
        p = state.proposals
        page.get_by_label("Source review links (one per line)").fill("javascript:alert(1)")
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(page.get_by_role("alert")).to_contain_text("HTTPS evidence link")
        assert len(p.requests) == 1
        p.current["title"] = '<img src=x onerror="window.reviewXss=true">'
        page.reload()
        expect(page.get_by_label("Title", exact=True)).to_have_value(p.current["title"])
        assert page.evaluate("window.reviewXss === undefined")
        p.read_status = 404
        page.reload()
        expect(page.get_by_role("heading", name="Metadata proposal unavailable")).to_be_visible()
        expect(page.get_by_label("Title", exact=True)).to_have_count(0)
        p.operations = []
        page.goto(state.origin)
        expect(page.get_by_role("link", name="Metadata proposals", exact=True)).to_have_count(0)
        page.goto(state.origin + "/schema-proposals/new")
        expect(page.get_by_role("heading", name="This page is unavailable")).to_be_visible()
        assert len(p.requests) == 1
