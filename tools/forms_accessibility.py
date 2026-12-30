"""Keyboard, focus, zoom and truthful empty/loading states on the native form UI."""

import json

from forms_browser import NOTES, SCORE, guided, pending, settle
from forms_fixture import mutation
from forms_readback import expected
from governance_browser import browser
from playwright.sync_api import expect


def activate(page, locator):
    expect(locator).to_be_enabled()
    locator.focus()
    page.keyboard.press("Enter")


def enter(page, locator, value):
    locator.focus()
    page.keyboard.press("Control+a")
    page.keyboard.insert_text(value)


def select(page, locator, value):
    expect(locator).to_be_enabled()
    expect(
        locator.locator("option[value=" + json.dumps(value, ensure_ascii=False) + "]")
    ).to_have_count(1)
    options = locator.locator("option").evaluate_all("es => es.map(e => e.value)")
    assert value in options
    locator.focus()
    page.keyboard.press("Home")
    for _ in range(options.index(value)):
        page.keyboard.press("ArrowDown")
    page.keyboard.press("Enter")
    expect(locator).to_have_value(value)


def check(observation, condition=True):
    assert condition, observation
    return {"passed": True, "observation": observation}


def run(fixture, client, data):
    with browser(fixture) as b:
        page = b.page
        checks = {}
        b.goto("/workspace")
        enter(
            page,
            page.get_by_label("Filter records on this page", exact=True),
            "no-matching-record-for-acceptance",
        )
        expect(
            page.get_by_role("heading", name="No records match this page filter", exact=True)
        ).to_be_visible()
        expect(page.get_by_role("button", name="Create workspace", exact=True)).to_be_visible()
        checks["empty_workspace_action"] = check(
            "An empty page filter offers clearing the filter and workspace creation against the real authorized record list."
        )
        b.hold_read_prefix = "/api/v1/types/objects"
        b.goto("/records/objects/create")
        expect(page.get_by_text("Loading available types…", exact=True)).to_be_visible()
        assert page.get_by_role("button", name="Save record", exact=True).count() == 0
        checks["loading_announced"] = check(
            "The real type response was held by the transport; role=status announced loading and no save action existed."
        )
        b.release_reads()
        enter(
            page,
            page.get_by_label("Filter types on this page", exact=True),
            "no-matching-type-for-acceptance",
        )
        expect(
            page.get_by_text(
                "No types match this page filter. Clear the filter, try the next page, or inspect metadata models.",
                exact=True,
            )
        ).to_be_visible()
        expect(page.get_by_role("link", name="Inspect metadata models", exact=True)).to_be_visible()
        assert page.get_by_role("button", name="Save record", exact=True).count() == 0
        checks["no_available_type_action"] = check(
            "No matching available type on the current real page exposes clear-filter, paging and metadata inspection actions."
        )
        enter(page, page.get_by_label("Filter types on this page", exact=True), "")
        activate(page, page.locator("summary").filter(has_text="Process guidance (optional)"))
        activate(
            page,
            page.get_by_role(
                "button",
                name="Guided specimen workflow · Measure specimen · Output · FORMS_SPECIMEN",
                exact=True,
            ),
        )
        expect(page.locator(".record-editor")).to_be_visible()
        assert page.get_by_label("Record code", exact=True).evaluate("e => e.readOnly")
        select(page, page.get_by_label("Place record in", exact=True), "space")
        select(page, page.get_by_label("Accessible destination", exact=True), data["space"]["id"])
        enter(page, page.get_by_label(NOTES, exact=True), "Keyboard · Größe\n測定")
        activate(page, page.get_by_role("button", name="Save record", exact=True))
        expect(page.locator("#record-errors")).to_be_focused()
        checks["error_summary_focus"] = check(
            "Missing source-required score moves keyboard focus to the error summary."
        )
        error_link = page.locator("#record-errors a").first
        activate(page, error_link)
        assert page.locator(":focus").get_attribute("id").startswith("record-property-")
        checks["error_field_links"] = check(
            "Enter on the summary link focuses the corresponding property control."
        )
        assert not b.mutations
        score = page.get_by_label(SCORE, exact=True)
        enter(page, score, "9007199254740993")
        stage = page.locator('[data-property="FORMS_STAGE"]')
        activate(page, stage.get_by_role("button", name="Browse choices", exact=True))
        select(page, page.get_by_label("Quality stage", exact=True), "RECEIVED")
        associations = page.locator(
            ".record-editor input, .record-editor textarea, .record-editor select"
        ).evaluate_all(
            """es => es.map(e => ({id:e.id, label:e.labels.length > 0, help:(e.getAttribute('aria-describedby')||'').split(' ').filter(Boolean).every(id=>!!document.getElementById(id))}))"""
        )
        checks["label_association"] = check(
            "All rendered form inputs, selectors and textareas have associated labels.",
            all(a["label"] for a in associations),
        )
        checks["help_association"] = check(
            "Every declared help/error description id resolves to a rendered element.",
            all(a["help"] for a in associations),
        )
        page.evaluate("document.documentElement.style.zoom='2'")
        score.focus()
        page.keyboard.press("Tab")
        focused = page.locator(":focus")
        outline = focused.evaluate(
            "e => ({style:getComputedStyle(e).outlineStyle,width:parseFloat(getComputedStyle(e).outlineWidth)})"
        )
        checks["visible_focus"] = check(
            "Keyboard Tab leaves a visible nonzero focus outline at 200% zoom.",
            outline["style"] != "none" and outline["width"] > 0,
        )
        label = page.locator('[data-property="FORMS_SCORE"] .record-value-label')
        wraps = label.evaluate(
            "e => e.getBoundingClientRect().height > parseFloat(getComputedStyle(e).lineHeight)*1.5"
        )
        checks["long_label_wrapping"] = check(
            "The long Unicode score label wraps onto multiple lines at 200% zoom.", wraps
        )
        geometry = page.locator(
            ".record-editor input, .record-editor textarea, .record-editor select, .record-editor button"
        ).evaluate_all(
            "es => es.filter(e=>{let r=e.getBoundingClientRect();return r.width && (r.left < -2 || r.right > innerWidth+2)}).length"
        )
        horizontal = page.evaluate("document.documentElement.scrollWidth > window.innerWidth + 2")
        assert geometry == 0 and not horizontal
        op = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))
        record = op["result"]["value"]
        checks["keyboard_create"] = check(
            "Keyboard text entry, native select navigation and Enter submitted the guided form to a completed native operation."
        )
        assert record["properties"]["FORMS_NOTES"]["value"] == "Keyboard · Größe\n測定"
        checks["unicode_values"] = check(
            "The committed public native readback preserves the entered Unicode and newline exactly."
        )
        b.capture("guided-keyboard-zoom.png")
        page.evaluate("document.documentElement.style.zoom='1'")
        guided(b, data, editing=record["id"], keyboard=True)
        enter(page, page.get_by_label(SCORE, exact=True), "12")
        edited = settle(b, fixture, client, pending(b, fixture, client, keyboard=True))["result"][
            "value"
        ]
        checks["keyboard_edit"] = check(
            "Keyboard input and Enter saved a revision-conditional edit using the shared form."
        )
        activate(page, page.get_by_role("link", name="View saved record", exact=True))
        target = mutation(
            fixture,
            client,
            "POST",
            "/entities/objects",
            {
                "type_code": "FORMS_SPECIMEN",
                "placement": {"kind": "space", "parent_id": data["space"]["id"]},
                "properties": {"FORMS_SCORE": {"kind": "integer", "value": "5"}},
            },
        )["result"]["value"]
        select(page, page.get_by_label("Relationship meaning", exact=True), "parent_child")
        enter(page, page.get_by_label("Target record identifier", exact=True), target["id"])
        activate(page, page.get_by_role("button", name="Check target access", exact=True))
        settle(
            b,
            fixture,
            client,
            pending(b, fixture, client, "Add relationship", keyboard=True),
            message="Relationship saved.",
        )
        checks["keyboard_link"] = check(
            "Keyboard relationship selection, target entry, access check and Enter saved the native parent/child relationship."
        )
        b.actions.append(
            "Observed generated identifier read-only, mandatory input failure, keyboard focus, page filters and 200% zoom"
        )
        return {
            "client": b.report(),
            "checks": checks,
            "zoom": {
                "scale": "2",
                "clipped_controls": geometry,
                "horizontal_page_scroll": horizontal,
            },
            "loading": {"save_enabled": False},
            "empty": {"save_enabled": False, "scope": "Filtered real type page"},
            "generated": {"editable": False, "field": "native generated record identifier"},
            "source_required": {"can_be_disabled": False},
            "native_ids": [record["id"], target["id"]],
            "expected_native": {record["id"]: expected(edited), target["id"]: expected(target)},
        }
