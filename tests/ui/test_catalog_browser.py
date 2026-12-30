"""T074: real WASM catalog discovery/inspection using controlled HTTP fixtures."""

import hashlib
import json
import os
import threading
from pathlib import Path

import pytest
import test_browser
from browser_catalog import Catalog
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def open_catalog(page, state):
    sign_in(page, state)
    page.get_by_role("link", name="Metadata models", exact=True).click()
    expect(page.get_by_role("heading", name="Metadata models", exact=True)).to_be_visible()


def test_catalog_is_supplied_paged_and_inspectable_without_activation(bundle, page):
    with application(bundle, prefix="/relocated/api/v1/") as state:
        state.catalog = c = Catalog()
        c.paged = True
        open_catalog(page, state)
        expect(page.get_by_text("source-maintainers-fixture", exact=True)).to_be_visible()
        expect(page.get_by_text("Available to inspect", exact=True)).to_be_visible()
        page.get_by_role("button", name="Next page", exact=True).click()
        expect(page.get_by_text("2.0.0", exact=True)).to_be_visible()
        page.get_by_role("button", name="First page", exact=True).click()
        expect(page.get_by_text("1.0.0", exact=True)).to_be_visible()
        page.get_by_role("link", name="Inspect definitions").click()
        expect(
            page.get_by_role("heading", name=c.release["bundle"]["package"]["name"])
        ).to_be_visible()
        expect(page.get_by_text(c.entry["content_digest"], exact=True)).to_be_visible()
        expect(page.get_by_text("Source maintainers", exact=True)).to_be_visible()
        page.get_by_role("button", name="QUALITY_SPECIMEN", exact=True).click()
        expect(page.get_by_role("heading", name="QUALITY_SPECIMEN", exact=True)).to_be_visible()
        page.get_by_role("button", name="Inspect assigned properties").click()
        expect(page.get_by_role("button", name="QUALITY_SCORE", exact=True)).to_be_visible()
        page.get_by_role("button", name="QUALITY_SCORE", exact=True).click()
        expect(page.get_by_text("Required", exact=True)).to_be_visible()
        page.get_by_role("button", name="Inspect property definition").click()
        expect(page.get_by_text("INTEGER", exact=True)).to_be_visible()
        page.get_by_label("Definition category").select_option("vocabularies")
        page.get_by_role("button", name="QUALITY_STAGES", exact=True).click()
        page.get_by_role("button", name="Inspect vocabulary terms").click()
        assert page.locator("tbody tr").count() == 2
        screenshot(page, "catalog-inspection.png")
        page.get_by_label("Search definitions").focus()
        page.keyboard.press("Tab")
        assert page.evaluate("document.activeElement.tagName") in {"BUTTON", "SELECT"}
        page.evaluate("document.documentElement.style.zoom = '2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        assert all(route.startswith("schema-catalog") for route in c.requests)


def test_catalog_errors_empty_state_capabilities_and_session_clear(bundle, page):
    with application(bundle) as state:
        state.catalog = c = Catalog()
        c.entries = []
        open_catalog(page, state)
        expect(page.get_by_role("heading", name="No supplied metadata models")).to_be_visible()
        c.status = 503
        page.get_by_role("button", name="Refresh catalog").click()
        expect(page.get_by_role("alert")).to_be_visible()
        c.status = None
        c.entries = [c.entry]
        page.get_by_role("button", name="Refresh catalog").click()
        page.get_by_role("link", name="Inspect definitions").click()
        expect(page.get_by_role("button", name="QUALITY_SPECIMEN", exact=True)).to_be_visible()
        c.status = 404
        page.get_by_role("button", name="Refresh definitions").click()
        expect(page.get_by_role("alert")).to_be_visible()
        expect(page.get_by_role("button", name="QUALITY_SPECIMEN", exact=True)).to_have_count(0)
        c.status = None
        started, release = threading.Event(), threading.Event()
        c.delay = started, release
        page.get_by_role("button", name="Refresh definitions").click()
        assert started.wait(5)
        page.get_by_role("button", name="Sign out", exact=True).click()
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        release.set()
        c.delay = None
        expect(page.get_by_role("button", name="QUALITY_SPECIMEN", exact=True)).to_have_count(0)
        c.operations = []
        sign_in(page, state)
        expect(page.get_by_role("link", name="Metadata models", exact=True)).to_have_count(0)
        page.goto(state.origin + "/schemata/fixture-release")
        expect(page.get_by_role("heading", name="This page is unavailable")).to_be_visible()


def test_definition_search_safe_text_and_bounds(bundle, page):
    with application(bundle) as state:
        state.catalog = c = Catalog()
        description = '<img src=x onerror="window.injected=true"> λ <script>bad()</script>'
        c.release["bundle"]["definitions"]["entityTypes"][0]["description"]["default"] = description
        c.entry["source_repository"] = "javascript:alert(1)"
        open_catalog(page, state)
        expect(page.locator('a[href^="javascript:"]')).to_have_count(0)
        page.get_by_role("link", name="Inspect definitions").click()
        page.get_by_role("button", name="QUALITY_SPECIMEN", exact=True).click()
        expect(
            page.get_by_role("region", name="Selected definition").get_by_text(
                description, exact=True
            )
        ).to_be_visible()
        assert page.evaluate("window.injected === undefined")
        page.get_by_role("button", name="Show complete definition").click()
        expect(page.locator("pre")).to_contain_text('"ancestry"')
        page.get_by_label("Search definitions").fill("no such definition")
        expect(page.get_by_text("No matching definitions", exact=True)).to_be_visible()
        c.oversized = True
        page.get_by_role("button", name="Refresh definitions").click()
        expect(page.get_by_role("alert")).to_contain_text("too large")
        c.oversized = "streamed"
        page.goto(state.origin + "/schemata")
        expect(page.get_by_role("alert")).to_contain_text("too large")


def test_complete_pinned_bam_browses_all_definition_categories(bundle, page):
    source = Path(os.environ["OPENMIS_BAM_PREPARED_BUNDLE"])
    assert source.is_absolute()
    manifest = json.loads(
        (Path(__file__).resolve().parents[2] / "fixtures/manifests/bam-v0.json").read_text()
    )
    assert (
        hashlib.sha256(source.read_bytes()).hexdigest()
        == manifest["normalization"]["bundle_sha256"]
    )
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    with application(bundle) as state:
        state.catalog = c = Catalog(source)
        open_catalog(page, state)
        page.get_by_role("link", name="Inspect definitions").click()
        expect(page.get_by_label("Definition category")).to_be_visible(timeout=120_000)
        counts = {
            "entityTypes": 247,
            "propertyDefinitions": 1447,
            "propertyAssignments": 4526,
            "vocabularies": 185,
            "vocabularyTerms": 5590,
            "behaviorReferences": 1,
        }
        for category, count in counts.items():
            page.get_by_label("Definition category").select_option(category)
            expect(
                page.get_by_role("status").filter(has_text="matching definitions")
            ).to_contain_text(str(count))
            assert page.locator("tbody tr").count() == min(count, 25)
        page.get_by_label("Definition category").select_option("vocabularyTerms")
        page.get_by_role("button", name="Next definitions").click()
        expect(page.get_by_role("status").filter(has_text="matching definitions")).to_contain_text(
            "26–50"
        )
        # Every definition remains accessible, including the end of the source artifact.
        last = c.release["bundle"]["definitions"]["vocabularyTerms"][-1]
        page.get_by_label("Definition category").select_option("vocabularies")
        page.get_by_label("Search definitions").fill(last["vocabulary"]["code"])
        page.get_by_role("button", name=last["vocabulary"]["code"], exact=True).click()
        page.get_by_role("button", name="Inspect vocabulary terms").click()
        page.get_by_label("Search definitions").fill(last["code"])
        page.get_by_role("button", name=last["code"], exact=True).click()
        page.get_by_role("button", name="Show complete definition").click()
        assert json.loads(page.locator("pre").inner_text()) == last
        screenshot(page, "catalog-bam.png")
        page.get_by_label("Definition category").select_option("propertyDefinitions")
        page.get_by_label("Search definitions").fill("BAM_FLOOR")
        page.get_by_role("button", name="BAM_FLOOR", exact=True).click()
        page.get_by_role("button", name="Inspect vocabulary", exact=True).click()
        expect(
            page.get_by_text(
                "This referenced definition is not included in this release.", exact=False
            )
        ).to_be_visible()
        assert len(c.requests) == 2  # one catalog page and one complete immutable release
    assert not errors
