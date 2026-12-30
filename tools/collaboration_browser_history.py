"""Paged native interval display with exact integers and native array NULLs."""

import json
import time

from collaboration_browser import CollaborationBrowser, open_record
from collaboration_history import compare, public
from collaboration_native import path
from collaboration_recovery import history as stored_history
from collaboration_recovery import multiset
from files_http import FileClient
from forms_fixture import mutation
from governance_browser import browser
from playwright.sync_api import expect


def observe_pages(b):
    panel = b.page.locator(".file-history")
    seen, texts = [], []
    while True:
        expect(panel.get_by_role("listitem").first).to_be_visible()
        responses = [r for r in b.reads if "/history?" in r["path"] and r["status"] == 200]
        current = responses[-1]["value"]
        assert current["items"]
        expect(panel.get_by_role("listitem")).to_have_count(len(current["items"]))
        for entry, element in zip(
            current["items"], panel.get_by_role("listitem").all(), strict=True
        ):
            expect(element).to_contain_text(entry["at"])
            expect(element).to_contain_text(entry["actor_id"] or "Actor not recorded")
            metadata = json.loads(entry["native_metadata"])
            expect(element).to_contain_text(metadata["valid_from"])
            seen.append(entry)
        texts.append(panel.inner_text())
        assert len(seen) <= 8192
        button = panel.get_by_role("button", name="Next history entries", exact=True)
        if current["page"]["next_cursor"] is None:
            expect(button).to_be_disabled()
            break
        previous = len(responses)
        button.click()
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            responses = [r for r in b.reads if "/history?" in r["path"] and r["status"] == 200]
            if len(responses) > previous:
                break
            b.page.wait_for_timeout(20)
        assert len(responses) == previous + 1
    return seen, texts


def run(fixture, client, data):
    # This native reference type is preserved from the original Java seed. Use
    # only fresh records; no existing baseline row or type is modified.
    record = mutation(
        fixture,
        client,
        "POST",
        "/entities/objects",
        {
            "type_code": "OM_FIXTURE_RECORD",
            "placement": {"kind": "space", "parent_id": data["forms"]["space"]["id"]},
            "properties": {
                "OM_FIXTURE_INTEGER": {"kind": "integer", "value": "9007199254740993"},
                "OM_FIXTURE_ARRAY_INTEGER": {
                    "kind": "array",
                    "element_kind": "integer",
                    "values": [
                        {"kind": "integer", "value": "9007199254740993"},
                        None,
                        {"kind": "integer", "value": "-9007199254740993"},
                    ],
                },
            },
        },
    )["result"]["value"]
    for step in range(27):
        record = mutation(
            fixture,
            client,
            "PATCH",
            path(record),
            {
                "properties": {
                    "OM_FIXTURE_INTEGER": {"kind": "integer", "value": str(9007199254740995 + step)}
                },
            },
            record["revision"],
        )["result"]["value"]
    before = stored_history(fixture, record["id"])
    with browser(fixture, browser_type=CollaborationBrowser) as b:
        open_record(b, record)
        panel = b.page.locator(".file-history")
        expect(panel.get_by_role("heading", name="Record history", exact=True)).to_be_visible()
        seen, texts = observe_pages(b)
        expected, pages = public(client, record["id"], limit=25)
        assert len(pages) > 1 and seen == expected
        assert len(seen) == len({e["id"] for e in seen})
        null_values = [json.loads(e["native_metadata"])["state"].get("value", {}) for e in seen]
        arrays = [v for v in null_values if v.get("kind") == "native_array"]
        assert any(None in v["values"] for v in arrays)
        assert any("null" in text and "9007199254740993" in text for text in texts)
        # A later real update must preserve every already-closed native interval.
        record = mutation(
            fixture,
            client,
            "PATCH",
            path(record),
            {
                "properties": {
                    "OM_FIXTURE_INTEGER": {"kind": "integer", "value": "9007199254741099"}
                },
            },
            record["revision"],
        )["result"]["value"]
        previous = len([r for r in b.reads if "/history?" in r["path"] and r["status"] == 200])
        panel.get_by_role("button", name="Refresh record history", exact=True).click()
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            responses = [r for r in b.reads if "/history?" in r["path"] and r["status"] == 200]
            if len(responses) > previous:
                break
            b.page.wait_for_timeout(20)
        assert len(responses) == previous + 1
        refreshed, refreshed_text = observe_pages(b)
        assert any("9007199254741099" in text for text in refreshed_text)
        after = stored_history(fixture, record["id"])
        assert not multiset(before) - multiset(after)
        final, _ = public(client, record["id"], limit=25)
        assert refreshed == final
        observer = FileClient(fixture.ready, principal="fixture_observer")
        hidden_status, hidden = observer.request("GET", path(record) + "/history?limit=25")
        assert hidden_status == 404 and "items" not in hidden
        b.actions.append(
            "Page through actual native intervals, exact integers and array NULLs; refresh after a committed edit"
        )
        graphical = b.report()
        b.capture("native-history.png")
    fixture.leave()
    return {
        "client": graphical,
        "history": {
            "visible": True,
            "paged": True,
            "preexisting_entries_preserved": True,
            "actor_time_values_visible": True,
            "native_nulls_and_large_numbers_preserved": True,
            "invented_entries": 0,
            "duplicate_entries": 0,
            "observed_pages": len(pages),
        },
        "hidden_history": {"status": hidden_status, "entries_disclosed": 0},
        "native_history": compare(fixture.reference, {record["id"]: final}),
    }
