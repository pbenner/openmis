"""Real shared record controls and routes against a controlled public API."""

import pytest
import test_browser
from browser_record_forms import RecordForms, entity
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def start(page, state):
    state.record_forms = RecordForms()
    sign_in(page, state)
    page.get_by_role("link", name="Research records", exact=True).click()
    page.get_by_role("link", name="New object", exact=True).click()
    page.get_by_role("button", name="Quality specimen · QUALITY_SPECIMEN", exact=True).click()
    expect(page.get_by_role("heading", name="Quality specimen", exact=True)).to_be_visible()


def fill(page):
    page.get_by_label("Record code", exact=True).fill("SAMPLE_Ü")
    page.get_by_label("Place record in", exact=True).select_option("space")
    page.get_by_label("Accessible destination", exact=True).select_option("LAB")
    page.get_by_label("Measurement score · Größe 測定", exact=True).fill("9007199254740993")


def test_create_edit_exact_values_and_workspace_navigation(bundle, page):
    with application(bundle) as state:
        start(page, state)
        fill(page)
        page.get_by_label("NOTES", exact=True).fill("Größe\n測定")
        page.get_by_label("EXACT_REAL", exact=True).fill("1.00000000000000000001")
        page.get_by_label("RAW_JSON", exact=True).fill('{"n":900719925474099312345}')
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        r = state.record_forms.requests[-1]["body"]
        assert r["properties"]["QUALITY_SCORE"]["value"] == "9007199254740993"
        assert r["properties"]["EXACT_REAL"]["value"] == "1.00000000000000000001"
        assert r["properties"]["NOTES"] == {"kind": "multiline_text", "value": "Größe\n測定"}
        assert "GENERATED" not in r["properties"]
        page.get_by_role("link", name="View saved record").click()
        expect(page.get_by_role("heading", name="SAMPLE_Ü", exact=True)).to_be_visible()
        expect(page.get_by_text("researcher · 2026-12-29T10:00:00Z", exact=True)).to_have_count(2)
        page.get_by_role("link", name="Edit record", exact=True).click()
        expect(page.get_by_label("Accessible destination", exact=True)).to_have_value("LAB")
        page.get_by_label("Measurement score · Größe 測定", exact=True).fill("8")
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        patch = state.record_forms.requests[-1]
        assert patch["revision"] == '"record:1"'
        assert patch["body"] == {"properties": {"QUALITY_SCORE": {"kind": "integer", "value": "8"}}}
        screenshot(page, "record-edited.png")


def test_validation_focus_pending_retry_and_preserved_inputs(bundle, page):
    with application(bundle) as state:
        start(page, state)
        fill(page)
        page.get_by_label("Measurement score · Größe 測定", exact=True).fill("invalid")
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.locator("#record-errors")).to_be_focused()
        expect(page.get_by_label("Measurement score · Größe 測定", exact=True)).to_have_value(
            "invalid"
        )
        page.get_by_label("Measurement score · Größe 測定", exact=True).fill("7")
        state.record_forms.reject = 422
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_role("link", name="Review the measurement score.")).to_be_visible()
        expect(page.locator("#record-errors")).to_be_focused()
        state.record_forms.reject = None
        state.record_forms.pending = True
        state.record_forms.drop = True
        page.get_by_role("button", name="Save record", exact=True).click()
        page.get_by_role("button", name="Retry the same request", exact=True).click()
        expect(page.get_by_role("button", name="Save record", exact=True)).to_be_disabled()
        expect(page.get_by_text("Record saved.", exact=True)).to_have_count(0)
        assert state.record_forms.requests[-1]["key"] == state.record_forms.requests[-2]["key"]
        assert state.record_forms.requests[-1]["body"] == state.record_forms.requests[-2]["body"]
        state.record_forms.finish()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible(timeout=10000)
        assert len(state.record_forms.receipts) == 1


def test_arrays_authorized_choices_keyboard_and_zoom(bundle, page):
    with application(bundle) as state:
        start(page, state)
        fill(page)
        state.record_forms.records[("objects", "TARGET")] = entity("objects", "TARGET")
        values = page.locator('[data-property="VALUES"]')
        values.get_by_role("button", name="Add value").click()
        values.get_by_label("Value 1", exact=True).fill("9007199254740993")
        values.get_by_role("button", name="Add value").click()
        values.get_by_label("Null member", exact=True).nth(1).check()
        stage = page.locator('[data-property="QUALITY_STAGE"]')
        stage.get_by_role("button", name="Browse choices").click()
        page.get_by_label("QUALITY_STAGE", exact=True).select_option("RECEIVED")
        ref = page.locator('[data-property="RELATED"]')
        ref.get_by_role("button", name="Browse choices").click()
        page.get_by_label("RELATED", exact=True).select_option("TARGET")
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        page.get_by_role("button", name="Save record", exact=True).focus()
        page.keyboard.press("Enter")
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        p = state.record_forms.requests[-1]["body"]["properties"]
        assert p["VALUES"]["values"] == [{"kind": "integer", "value": "9007199254740993"}, None]
        assert p["QUALITY_STAGE"]["value"]["term_code"] == "RECEIVED"
        assert p["RELATED"]["value"] == {"kind": "objects", "id": "TARGET"}
        screenshot(page, "record-zoom.png")


def test_workspace_creation_and_empty_type_state(bundle, page):
    with application(bundle) as state:
        state.record_forms = RecordForms()
        state.record_forms.records.clear()
        sign_in(page, state)
        page.get_by_role("link", name="Research records", exact=True).click()
        expect(
            page.get_by_role("heading", name="No accessible records on this page")
        ).to_be_visible()
        page.get_by_label("Workspace code", exact=True).fill("NEWLAB")
        page.get_by_label("Workspace description", exact=True).fill("Größe and measurements")
        page.get_by_role("button", name="Create workspace", exact=True).click()
        expect(page.get_by_text("Workspace created.", exact=True)).to_be_visible()
        page.get_by_label("Workspace kind", exact=True).select_option("projects")
        page.get_by_label("Workspace code", exact=True).fill("PROJECT")
        page.get_by_label("Accessible destination", exact=True).select_option("NEWLAB")
        page.get_by_role("button", name="Create workspace", exact=True).click()
        expect(page.get_by_text("Workspace created.", exact=True)).to_be_visible()
        assert state.record_forms.requests[-1]["body"] == {
            "code": "PROJECT",
            "description": "Größe and measurements",
            "placement": {"kind": "space", "parent_id": "NEWLAB"},
        }
        state.record_forms.empty = True
        page.get_by_role("link", name="New object", exact=True).click()
        expect(
            page.get_by_text(
                "No available types on this page. Ask a data steward about the approved metadata models.",
                exact=True,
            )
        ).to_be_visible()
        expect(page.get_by_role("button", name="Save record", exact=True)).to_have_count(0)


def test_readonly_mode_keeps_research_visible_without_save_controls(bundle, page):
    with application(bundle) as state:
        state.record_forms = RecordForms()
        state.record_forms.write_mode = "read_only"
        sign_in(page, state)
        page.get_by_role("link", name="Research records", exact=True).click()
        expect(page.get_by_role("link", name="LAB", exact=True)).to_be_visible()
        expect(page.get_by_role("button", name="Create workspace", exact=True)).to_have_count(0)
        page.get_by_role("link", name="LAB", exact=True).click()
        expect(page.get_by_role("heading", name="LAB", exact=True)).to_be_visible()
        expect(page.get_by_role("link", name="Edit record", exact=True)).to_have_count(0)


def test_relationship_meanings_authorized_targets_and_return_navigation(bundle, page):
    with application(bundle) as state:
        state.record_forms = RecordForms()
        source = entity("objects", "SOURCE", {"QUALITY_SCORE": {"kind": "integer", "value": "7"}})
        source["id"] = "source/ü"
        state.record_forms.records[("objects", source["id"])] = source
        state.record_forms.records[("objects", "TARGET")] = entity("objects", "TARGET")
        sign_in(page, state)
        page.goto(state.origin + "/records/objects/id/source%2F%C3%BC")
        page.get_by_label("Target record identifier", exact=True).fill("TARGET")
        page.get_by_role("button", name="Check target access", exact=True).click()
        expect(page.get_by_text("Accessible target: TARGET", exact=False)).to_be_visible()
        page.get_by_role("button", name="Add relationship", exact=True).click()
        expect(page.get_by_text("Relationship saved.", exact=True)).to_be_visible()
        first = state.record_forms.requests[-1]["body"]
        assert first["kind"] == "parent_child" and "property_code" not in first
        assert "RELATED" not in source["properties"]
        page.locator(".relation-row").get_by_role("link", name="TARGET", exact=True).click()
        expect(page.get_by_role("heading", name="TARGET", exact=True)).to_be_visible()
        page.get_by_role("link", name="← Previous record", exact=True).click()
        page.get_by_label("Relationship meaning", exact=True).select_option("semantic_reference")
        page.get_by_label("Reference property", exact=True).select_option("RELATED")
        page.get_by_label("Target record identifier", exact=True).fill("TARGET")
        page.get_by_role("button", name="Check target access", exact=True).click()
        expect(page.get_by_role("button", name="Add relationship", exact=True)).to_be_enabled()
        page.get_by_role("button", name="Add relationship", exact=True).focus()
        page.keyboard.press("Enter")
        expect(page.get_by_text("Relationship saved.", exact=True)).to_be_visible()
        second = state.record_forms.requests[-1]["body"]
        assert second["kind"] == "semantic_reference" and second["property_code"] == "RELATED"
        assert len(state.record_forms.relations) == 2
        expect(page.locator(".relation-row")).to_have_count(2)
        page.get_by_role("button", name="Refresh record", exact=True).click()
        page.get_by_label("Target record identifier", exact=True).fill("inaccessible")
        page.get_by_role("button", name="Check target access", exact=True).click()
        expect(
            page.get_by_text(
                "The target is unavailable or not accessible. Check the identifier and your access.",
                exact=True,
            )
        ).to_be_visible()
        expect(page.get_by_role("button", name="Add relationship", exact=True)).to_be_disabled()
        assert len(state.record_forms.relations) == 2
        screenshot(page, "record-relations.png")


def test_published_process_binding_pins_context_and_requires_node_fields(bundle, page):
    import copy

    from browser_catalog import Catalog
    from browser_processes import Processes

    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    with application(bundle) as state:
        state.record_forms = RecordForms()
        state.record_forms.features = ["process_submission_context/1"]
        state.catalog = Catalog()
        state.processes = Processes()
        binding = {
            "schema_release_id": state.catalog.entry["id"],
            "kind": "objects",
            "type_code": "QUALITY_SPECIMEN",
        }
        process = {
            "id": "measurement",
            "revision": "process:measurement:2",
            "name": "Measurements",
            "purpose": "Record measurements",
            "workspace": {"kind": "spaces", "id": "LAB"},
            "schema_release_ids": [binding["schema_release_id"]],
            "proposal_ids": [],
            "steps": [
                {
                    "id": "measure",
                    "title": "Measure",
                    "instructions": "Record stage",
                    "responsible_roles": [],
                    "inputs": [],
                    "outputs": [binding],
                    "required_properties": [{"type": binding, "property_code": "QUALITY_STAGE"}],
                    "depends_on": [],
                }
            ],
            "state": "published",
            "published_revision": "process:measurement:2",
            "author_id": "steward",
            "updated_at": "2026-12-29T10:00:00Z",
        }
        state.processes.current = process
        state.processes.history[process["revision"]] = copy.deepcopy(process)
        sign_in(page, state)
        page.get_by_role("link", name="Research records", exact=True).click()
        page.get_by_role("link", name="New object", exact=True).click()
        page.get_by_text("Process guidance (optional)", exact=True).click()
        page.get_by_role(
            "button", name="Measurements · Measure · Output · QUALITY_SPECIMEN", exact=True
        ).click()
        expect(page.get_by_role("heading", name="Quality specimen", exact=True)).to_be_visible()
        fill(page)
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.locator('[data-property="QUALITY_STAGE"] .error')).to_be_visible()
        assert not state.record_forms.requests
        state.processes.current = dict(
            process, revision="process:measurement:3", state="draft", published_revision=None
        )
        stage = page.locator('[data-property="QUALITY_STAGE"]')
        stage.get_by_role("button", name="Browse choices").click()
        page.get_by_label("QUALITY_STAGE", exact=True).select_option("RECEIVED")
        page.get_by_role("button", name="Save record", exact=True).click()
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        context = state.record_forms.requests[-1]["body"]["process_context"]
        assert context == {
            "process_id": process["id"],
            "process_revision": process["revision"],
            "node_id": "measure",
            "binding_role": "output",
            "binding": binding,
        }
        screenshot(page, "guided-record-saved.png")
        assert not errors
