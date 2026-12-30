"""Shared WASM search navigation with actual native records and API responses."""

import json
from urllib.parse import parse_qs, urlsplit

from files_data import prepare, specimen
from files_guidance_setup import fault
from files_search_predicates import ready_search
from forms_browser import SCORE
from forms_fixture import mutation
from governance_browser import Browser, browser
from playwright.sync_api import expect


class SearchBrowser(Browser):
    def __init__(self, *args, **kwargs):
        self.searches = []
        super().__init__(*args, **kwargs)

    def observe_response(self, request, path, status, headers, body):
        if path == "/api/v1/search" and request.method == "POST":
            self.searches.append(
                {
                    "request": json.loads(request.post_data),
                    "status": status,
                    "response": json.loads(body),
                }
            )


def seed(fixture, client):
    data = prepare(fixture, client)
    records = []
    prefix = f"SIMILAR_{fixture.writer['epoch']}_"
    for index in range(26):
        value = specimen(data)
        value["code"] = prefix + f"{index:02}"
        records.append(
            mutation(fixture, client, "POST", "/entities/objects", value)["result"]["value"]
        )
    mutation(
        fixture,
        client,
        "POST",
        "/relations",
        {
            "kind": "parent_child",
            "source": {"kind": "objects", "id": records[-1]["id"]},
            "target": {"kind": "objects", "id": records[0]["id"]},
        },
    )
    other = mutation(
        fixture, client, "POST", "/entities/spaces", {"code": f"HIDDEN_{fixture.writer['epoch']}"}
    )["result"]["value"]
    value = specimen(data, other["id"])
    value["code"] = prefix + "HIDDEN"
    hidden = mutation(fixture, client, "POST", "/entities/objects", value)["result"]["value"]
    return data, records, prefix, hidden


def view(page):
    return json.loads(parse_qs(urlsplit(page.url).query)["view"][0])


def typed_filter(page, prefix):
    page.get_by_label("Identifier, code or name").fill(prefix)
    page.get_by_label("Entity type code", exact=True).fill("FORMS_SPECIMEN")
    page.get_by_label("Sort results by").select_option("code")
    page.get_by_text("Add a metadata filter", exact=True).click()
    page.get_by_label("Metadata property code", exact=True).fill("FORMS_SCORE")
    page.get_by_role("button", name="Load property", exact=True).click()
    expect(page.get_by_label(SCORE, exact=True)).to_be_visible()
    page.get_by_label("Comparison", exact=True).select_option("gte")
    page.get_by_label(SCORE, exact=True).fill("9007199254740993")
    page.get_by_role("button", name="Add filter to view", exact=True).click()
    page.get_by_role("button", name="Search records", exact=True).click()
    expect(page.get_by_role("button", name="Next results", exact=True)).to_be_enabled()


def navigation(fixture, client, _size):
    data, records, prefix, hidden = seed(fixture, client)
    ready_search(client, {"kinds": ["objects"], "query": prefix})
    access = {"kind": "workspace_access", "writable_space": data["forms"]["space"]["id"]}
    fault(fixture, access)
    try:
        with browser(fixture, browser_type=SearchBrowser) as b:
            page = b.page
            b.goto("/records")
            expect(page.get_by_text("Search is ready.", exact=True)).to_be_visible()
            typed_filter(page, prefix)
            request = b.searches[-1]["request"]
            assert request["filter"]["filters"][0]["value"] == {
                "kind": "integer",
                "value": "9007199254740993",
            }
            first = page.locator(".search-result .record-id").all_text_contents()
            assert len(first) == 25
            page.get_by_role("button", name="Next results", exact=True).click()
            expect(page.locator(".search-result")).to_have_count(1)
            second = page.locator(".search-result .record-id").all_text_contents()
            ids = first + second
            assert ids == [r["id"] for r in records] and len(set(ids)) == len(ids)
            selected = records[-1]
            before = view(page)
            assert before["cursor"]
            page.get_by_role("link", name=selected["code"], exact=True).click()
            expect(page.get_by_role("heading", name=selected["code"], exact=True)).to_be_visible()
            before["selected"] = {"kind": "objects", "id": selected["id"]}
            page.get_by_role("link", name=records[0]["id"], exact=True).click()
            expect(page.get_by_role("heading", name=records[0]["code"], exact=True)).to_be_visible()
            expect(page.get_by_role("link", name="← Previous record", exact=True)).to_be_visible()
            page.get_by_role("link", name="Return to original record", exact=True).click()
            expect(page.get_by_role("heading", name=selected["code"], exact=True)).to_be_visible()
            page.get_by_role("link", name="Return to search results", exact=True).click()
            expect(page.locator(".search-result.selected")).to_contain_text(selected["id"])
            after = view(page)
            assert after == before
            visible = page.locator("body").inner_text()
            assert hidden["id"] not in visible and hidden["code"] not in visible
            for response in b.searches:
                assert response["status"] == 200
                assert "count" not in response["response"] and "total" not in response["response"]
                assert hidden["id"] not in json.dumps(response["response"])
            b.actions.extend(
                [
                    "Apply typed metadata filter with exact large integer",
                    "Page through 26 real native objects",
                    "Follow native parent-child relationship and return with filter, sort, cursor and selection intact",
                ]
            )
            b.capture("native-search-navigation.png")

            def retained(v):
                return {
                    "filter": v["filters"],
                    "sort": {"field": v["sort_field"], "descending": v["descending"]},
                    "cursor": v["cursor"],
                    "selected_id": v["selected"]["id"],
                }

            return {
                "client": b.report(),
                "similar_name_records": [{"id": r["id"], "code": r["code"]} for r in records],
                "actions": {
                    name: {"completed": True}
                    for name in (
                        "typed_filter",
                        "next_page",
                        "select_record",
                        "follow_relationship",
                        "return_to_results",
                    )
                },
                "paged_ids": ids,
                "selected_record": selected,
                "expected_record": records[-1],
                "before_navigation": retained(before),
                "after_return": retained(after),
                "hidden_record_identity_visible": False,
                "unfiltered_count_visible": False,
                "search_observations": b.searches,
            }
    finally:
        fault(fixture, access, restore=True)
