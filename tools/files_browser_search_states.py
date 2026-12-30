"""Observe real indexing states, publication barriers and expired generations in WASM."""

import time

from files_browser_search import SearchBrowser, seed, typed_filter
from files_data import specimen
from files_search_observations import ready
from fixture_transport import opener
from governance_browser import NoRedirect, browser
from playwright.sync_api import expect


def run(fixture, client, _size):
    assert fixture.settings["background_projection"] is False
    data, records, prefix, _hidden = seed(fixture, client)
    states = {}
    with browser(fixture, browser_type=SearchBrowser) as b:
        page = b.page

        def capture(name, message, *, complete=False, action=None):
            node = page.get_by_text(message, exact=False)
            expect(node).to_be_visible()
            text = node.inner_text()
            assert node.evaluate(
                "e => !!e.closest('[role=status],[role=alert],[aria-live=polite],[aria-live=assertive]')"
            )
            if not complete:
                expect(
                    page.get_by_role("heading", name="No accessible records match this view")
                ).to_have_count(0)
            observed = {"message": text, "announced": True, "complete_results_claimed": complete}
            if action:
                control = page.get_by_role("button", name=action, exact=True)
                expect(control).to_be_enabled()
                count = len(b.searches)
                control.click()
                deadline = time.monotonic() + 30
                while len(b.searches) == count:
                    assert time.monotonic() < deadline
                    page.wait_for_timeout(20)
                observed["recovery_action_operable"] = True
            states[name] = observed
            b.capture("native-search-state-" + name + ".png")

        b.hold_write_prefix = "/api/v1/search"
        b.goto("/records")
        deadline = time.monotonic() + 60
        while not b.held_reads:
            assert time.monotonic() < deadline
            page.wait_for_timeout(20)
        capture("loading", "Searching accessible records…")
        b.release_reads()
        capture("rebuilding", "The search index is rebuilding.", action="Check search readiness")
        page.get_by_text("Open a record by identifier", exact=True).click()
        page.get_by_label("Exact record identifier", exact=True).fill(records[0]["id"])
        page.get_by_role("button", name="Open record", exact=True).click()
        expect(page.get_by_role("heading", name=records[0]["code"], exact=True)).to_be_visible()
        direct = {"expected_record_opened": True, "id": records[0]["id"]}
        page.get_by_role("link", name="Return to search results", exact=True).click()
        expect(page.get_by_text("The search index is rebuilding.", exact=False)).to_be_visible()
        status, queued = client.request("POST", "/entities/objects", specimen(data))
        assert status == 202
        result = fixture.dispatch(queued["id"], "after_commit_decision")
        assert result["dispatch_status"] == "recovering"
        try:
            page.get_by_role("button", name="Check search readiness", exact=True).click()
            capture(
                "unavailable", "Search is temporarily unavailable.", action="Check search readiness"
            )
        finally:
            result = fixture.dispatch(queued["id"], resume_decided=True)
            assert result["dispatch_status"] == "completed"
        ready(fixture)
        page.get_by_label("Identifier, code or name", exact=True).fill(prefix + "NO_MATCH")
        page.get_by_role("button", name="Search records", exact=True).click()
        expect(page.get_by_text("Search is ready.", exact=True)).to_be_visible()
        assert b.searches[-1]["response"]["page"]["index_status"] == "ready"
        capture(
            "empty", "No accessible records match this view", complete=True, action="Clear search"
        )
        states["empty"]["index_status"] = "ready"
        typed_filter(page, prefix)
        page.get_by_role("button", name="Next results", exact=True).click()
        expect(page.locator(".search-result")).to_have_count(2)
        # There are 26 selected records and one queued specimen with no prefix;
        # the hidden-space record is visible to this administrator: 27 matches.
        retained = page.url
        before_generation = b.searches[-1]["response"]["page"]["index_generation"]
        fixture.leave()
        fixture.enter()
        client.rebind(fixture.ready)
        b.http = opener(fixture.ready, NoRedirect())
        b.session()
        page.goto(retained)
        message = "The results changed while you were browsing. Restart from the first page; your filters have been kept."
        expect(page.get_by_text(message, exact=True)).to_be_visible()
        expect(page.get_by_label("Identifier, code or name", exact=True)).to_have_value(prefix)
        assert (
            b.searches[-1]["status"] == 409 and b.searches[-1]["response"]["code"] == "stale_cursor"
        )
        capture("stale_cursor", message, action="Restart from first page")
        states["stale_cursor"]["user_filter_retained"] = True
        expect(page.get_by_text("The search index is rebuilding.", exact=False)).to_be_visible()
        after = ready(fixture)
        assert after["generation"] != before_generation
        page.get_by_role("button", name="Check search readiness", exact=True).click()
        expect(page.get_by_role("button", name="Next results", exact=True)).to_be_enabled()
        b.actions.extend(
            [
                "Hold an actual search reply to observe loading",
                "Open a native record during rebuilding",
                "Observe an actual durable publication barrier",
                "Observe complete empty results, then restart search",
                "Retire the writer, return from Java, reject the stale cursor and rebuild",
            ]
        )
        return {
            "client": b.report(),
            "states": states,
            "direct_identifier_during_rebuild": direct,
            "search_observations": b.searches,
            "before_generation": before_generation,
            "after_generation": after["generation"],
        }
