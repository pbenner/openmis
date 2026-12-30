"""Search and contextual record navigation in the packaged shared WASM UI."""

import json
from urllib.parse import parse_qs, urlsplit

import pytest
import test_browser
from browser_record_search import RecordSearch
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def start(page, state):
    state.record_forms = RecordSearch()
    sign_in(page, state)
    page.get_by_role("link", name="Research records", exact=True).click()
    expect(page.get_by_text("Search is ready.", exact=True)).to_be_visible()
    return state.record_forms


def load_property(page, code):
    page.get_by_label("Metadata property code", exact=True).fill(code)
    page.get_by_role("button", name="Load property", exact=True).click()
    expect(page.get_by_role("heading", name=f"{code} · {code}", exact=True)).to_be_visible()


def test_search_preserves_filters_paging_selection_and_relationship_context(bundle, page):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    with application(bundle, prefix="/research/api/v1/") as state:
        api = start(page, state)
        page.get_by_label("Identifier, code or name").fill("measurement ü")
        page.get_by_label("Entity type code", exact=True).fill("QUALITY_SPECIMEN")
        page.get_by_label("Location", exact=True).fill("space:LAB")
        page.get_by_label("Sort results by").select_option("name")
        page.get_by_label("Descending order").check()
        page.get_by_text("Add a metadata filter", exact=True).click()
        load_property(page, "QUALITY_SCORE")
        page.get_by_label("Comparison", exact=True).select_option("gte")
        page.get_by_label("QUALITY_SCORE", exact=True).fill("9007199254740993")
        page.get_by_role("button", name="Add filter to view").click()
        expect(
            page.get_by_text("QUALITY_SCORE · is at least · 9007199254740993", exact=True)
        ).to_be_visible()
        expect(page.get_by_role("button", name="Next results")).to_be_disabled()
        page.get_by_role("button", name="Search records", exact=True).focus()
        page.keyboard.press("Enter")
        expect(page.get_by_role("button", name="Next results")).to_be_enabled()
        expected = copy_request(api.searches[-1])
        assert expected["filter"]["filters"][0]["value"] == {
            "kind": "integer",
            "value": "9007199254740993",
        }
        assert expected["sort"] == [{"field": "name", "direction": "desc"}]
        page.get_by_role("button", name="Next results").click()
        expect(page.locator(".search-result")).to_have_count(2)
        matches = page.locator(".search-result")
        expect(matches.nth(0)).to_contain_text("similar-one")
        expect(matches.nth(1)).to_contain_text("similar-two")
        expect(matches.nth(1)).to_contain_text("OTHER")
        matches.nth(1).get_by_role("link", name="SAMPLE", exact=True).click()
        expect(page.get_by_role("heading", name="SAMPLE", exact=True)).to_be_visible()
        page.get_by_role("link", name="related", exact=True).click()
        expect(page.get_by_role("heading", name="related", exact=True)).to_be_visible()
        expect(page.get_by_role("link", name="← Previous record", exact=True)).to_be_visible()
        page.get_by_role("link", name="Space · LAB", exact=True).click()
        expect(page.get_by_role("heading", name="LAB", exact=True)).to_be_visible()
        page.get_by_role("link", name="Return to original record", exact=True).click()
        expect(page.get_by_role("heading", name="SAMPLE", exact=True)).to_be_visible()
        page.get_by_role("link", name="Return to search results", exact=True).click()
        expect(page.locator(".search-result.selected")).to_contain_text("similar-two")
        expect(page.get_by_label("Identifier, code or name")).to_have_value("measurement ü")
        expect(page.get_by_label("Sort results by")).to_have_value("name")
        expect(page.get_by_label("Descending order")).to_be_checked()
        assert api.searches[-1] == {**expected, "cursor": "second-page"}
        saved = json.loads(parse_qs(urlsplit(page.url).query)["view"][0])
        assert saved["selected"] == {"kind": "objects", "id": "similar-two"}
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        screenshot(page, "search-context-zoom.png")
        assert not errors


def copy_request(value):
    return json.loads(json.dumps(value))


def test_search_readiness_stale_cursor_empty_and_direct_lookup(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        page.get_by_label("Identifier, code or name").fill("kept filter")
        page.get_by_role("button", name="Search records", exact=True).click()
        expect(page.get_by_role("button", name="Next results")).to_be_enabled()
        api.search_error = "stale_cursor"
        page.get_by_role("button", name="Next results").click()
        expect(
            page.get_by_text(
                "The results changed while you were browsing. Restart from the first page; your filters have been kept.",
                exact=True,
            )
        ).to_be_visible()
        api.search_error = None
        api.index_status = "rebuilding"
        page.get_by_role("button", name="Restart from first page").click()
        expect(page.get_by_text("The search index is rebuilding.", exact=False)).to_be_visible()
        expect(
            page.get_by_role("heading", name="No accessible records match this view")
        ).to_have_count(0)
        expect(page.get_by_label("Identifier, code or name")).to_have_value("kept filter")
        assert "cursor" not in api.searches[-1]
        page.get_by_text("Open a record by identifier", exact=True).click()
        page.get_by_label("Exact record identifier").fill("similar-two")
        page.get_by_role("button", name="Open record", exact=True).click()
        expect(page.get_by_role("heading", name="SAMPLE", exact=True)).to_be_visible()
        api.index_status = "unavailable"
        page.get_by_role("link", name="Return to search results", exact=True).click()
        expect(page.get_by_text("Search is temporarily unavailable.", exact=False)).to_be_visible()
        expect(page.get_by_role("button", name="Next results")).to_be_disabled()
        api.index_status = "ready"
        api.empty_results = True
        page.get_by_role("button", name="Check search readiness").click()
        expect(
            page.get_by_role("heading", name="No accessible records match this view")
        ).to_be_visible()


def test_search_typed_choices_arrays_validation_and_filter_removal(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        page.get_by_text("Add a metadata filter", exact=True).click()
        load_property(page, "QUALITY_SCORE")
        page.get_by_label("QUALITY_SCORE", exact=True).fill("1.5")
        page.get_by_role("button", name="Add filter to view").click()
        expect(page.get_by_label("QUALITY_SCORE", exact=True)).to_have_attribute(
            "aria-invalid", "true"
        )
        expect(page.get_by_role("button", name="Remove filter 1")).to_have_count(0)
        load_property(page, "VALUES")
        values = page.locator('[data-property="VALUES"]')
        values.get_by_role("button", name="Add value").click()
        values.get_by_label("Value 1", exact=True).fill("9007199254740993")
        values.get_by_role("button", name="Add value").click()
        values.get_by_label("Null member", exact=True).nth(1).check()
        page.get_by_role("button", name="Add filter to view").click()
        load_property(page, "QUALITY_STAGE")
        page.get_by_role("button", name="Browse choices").click()
        page.get_by_label("QUALITY_STAGE", exact=True).select_option("RECEIVED")
        page.get_by_role("button", name="Add filter to view").click()
        load_property(page, "RELATED")
        page.get_by_role("button", name="Browse choices").click()
        page.get_by_label("RELATED", exact=True).select_option("related")
        page.get_by_role("button", name="Add filter to view").click()
        page.get_by_role("button", name="Search records", exact=True).click()
        expect(page.get_by_role("button", name="Next results")).to_be_enabled()
        filters = api.searches[-1]["filter"]["filters"]
        assert filters[0]["value"]["values"] == [
            {"kind": "integer", "value": "9007199254740993"},
            None,
        ]
        assert filters[1]["value"]["value"]["term_code"] == "RECEIVED"
        assert filters[2]["value"]["value"] == {"kind": "objects", "id": "related"}
        page.get_by_role("button", name="Remove filter 2", exact=True).click()
        page.get_by_role("button", name="Search records", exact=True).click()
        expect(page.get_by_role("button", name="Next results")).to_be_enabled()
        assert [f["field"] for f in api.searches[-1]["filter"]["filters"]] == [
            "property:VALUES",
            "property:RELATED",
        ]


def test_oversized_search_keeps_current_results_and_focuses_actionable_error(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        before = len(api.searches)
        page.get_by_text("Add a metadata filter", exact=True).click()
        load_property(page, "NOTES")
        page.get_by_label("NOTES", exact=True).fill("x" * 8192)
        page.get_by_role("button", name="Add filter to view").click()
        page.get_by_role("button", name="Search records", exact=True).click()
        expect(page.locator("#search-errors")).to_be_focused()
        expect(page.locator("#search-errors")).to_contain_text("Use fewer or shorter filters")
        assert len(api.searches) == before
        expect(page.locator(".search-result")).to_have_count(1)
        page.get_by_role("button", name="Clear search", exact=True).click()
        expect(page.locator("#search-errors")).to_be_hidden()
        expect(page.get_by_role("button", name="Next results")).to_be_enabled()
