"""Real shared file panels against controlled public APIs; not native acceptance."""

import copy

import pytest
import test_browser
from browser_files import Files
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


def start(page, state, readonly=False):
    state.record_forms = Files()
    if readonly:
        state.record_forms.write_mode = "read_only"
    sign_in(page, state)
    page.goto(state.origin + "/records/objects/id/OWNER")
    expect(page.get_by_role("heading", name="Mutable files", exact=True)).to_be_visible()
    expect(page.get_by_role("button", name="Inspect measurements ü.txt")).to_be_visible()
    return state.record_forms


def inspect(page, name="measurements ü.txt"):
    page.get_by_role("button", name=f"Inspect {name}", exact=True).click()
    expect(page.get_by_role("heading", name="OpenMIS annotations", exact=True)).to_be_visible()


def action(page, value):
    page.get_by_label("File action", exact=True).select_option(value)


def outcome(page, text):
    expect(page.get_by_text(text, exact=True)).to_be_visible()


def test_immutable_dataset_availability_and_available_record_history(bundle, page):
    with application(bundle) as state:
        start(page, state)
        history = page.locator(".file-history")
        expect(history).to_contain_text("9007199254740993")
        expect(history).to_contain_text("Property changed")
        for dataset, message in [
            ("AVAILABLE", "Registered file content is available."),
            ("ARCHIVED", "This dataset is archived."),
            ("MISSING", "Dataset storage is unavailable."),
            ("EXTERNAL", "These files are held externally"),
            ("CONTAINER", "This dataset is a container."),
            ("UNINDEXED", "The file index is unavailable."),
        ]:
            page.goto(state.origin + f"/records/datasets/id/{dataset}")
            panel = page.get_by_role("region", name="Dataset files", exact=True)
            expect(panel).to_contain_text(message)
            expect(panel).to_contain_text("Registered dataset files are immutable.")
            expect(page.get_by_label("File action", exact=True)).to_have_count(0)
            expect(page.get_by_text("No registered files on this page.", exact=True)).to_have_count(
                0
            )
            if dataset == "AVAILABLE":
                expect(panel).to_contain_text("9007199254740993 bytes")
        screenshot(page, "dataset-unindexed.png")


def test_annotations_are_separate_and_errors_preserve_edits_and_focus(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        inspect(page)
        native_before = copy.deepcopy(api.files["one"]["modified"])
        page.get_by_label("OpenMIS description", exact=True).fill("A measurement note")
        page.get_by_label("OpenMIS annotation metadata (JSON)", exact=True).fill("invalid")
        page.get_by_role("button", name="Save file annotations").click()
        expect(page.locator("#file-action-errors")).to_be_focused()
        page.get_by_role(
            "link", name="Enter valid JSON for the annotation metadata, or keep its previous value."
        ).click()
        expect(page.get_by_label("OpenMIS annotation metadata (JSON)", exact=True)).to_be_focused()
        page.get_by_label("OpenMIS annotation metadata (JSON)", exact=True).fill(
            '{"n":9007199254740993}'
        )
        api.reject_file = 412
        page.get_by_role("button", name="Save file annotations").click()
        expect(page.get_by_text("Your edits are retained.", exact=False)).to_be_visible()
        expect(page.get_by_label("OpenMIS description", exact=True)).to_have_value(
            "A measurement note"
        )
        api.reject_file = None
        page.get_by_role("button", name="Save file annotations").click()
        outcome(page, "OpenMIS file annotations saved.")
        assert api.files["one"]["metadata"] == '{"n":9007199254740993}'
        assert api.files["one"]["version"] == "content:1"
        assert api.files["one"]["modified"] == native_before
        assert api.files["one"]["annotation_modified"]["actor_id"] == "researcher"
        expect(page.locator(".file-detail")).to_contain_text("visible only in OpenMIS")


def test_directories_rename_copy_move_trash_restore_and_confirmed_purge(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        page.get_by_text("Create directory", exact=True).first.click()
        page.get_by_role("button", name="Create directory", exact=True).click()
        expect(page.get_by_label("New directory name")).to_be_focused()
        assert not api.requests
        page.get_by_label("New directory name").fill("New measurements 測定")
        page.get_by_role("button", name="Create directory", exact=True).click()
        outcome(page, "Directory created.")
        inspect(page)
        action(page, "rename")
        page.get_by_label("New file or directory name").fill("renamed ü.txt")
        page.get_by_role("button", name="Rename content").click()
        outcome(page, "Content moved.")
        expect(page.get_by_role("button", name="Inspect renamed ü.txt")).to_be_visible()
        action(page, "copy")
        page.get_by_label("New file or directory name").fill("copy ü.txt")
        page.get_by_role("button", name="Choose folder Folder", exact=True).click()
        page.get_by_role("button", name="Copy content", exact=True).click()
        outcome(page, "Content copied.")
        copied = next(f for f in api.files.values() if f["name"] == "copy ü.txt")
        assert copied["parent_id"] == "folder"
        action(page, "trash")
        page.get_by_role("button", name="Move content to trash", exact=True).click()
        outcome(page, "Content moved to trash.")
        action(page, "restore")
        page.get_by_role("button", name="Restore content", exact=True).click()
        outcome(page, "Content restored.")
        action(page, "trash")
        page.get_by_role("button", name="Move content to trash", exact=True).click()
        outcome(page, "Content moved to trash.")
        action(page, "purge")
        page.get_by_role("button", name="Permanently delete content", exact=True).click()
        expect(page.locator("#file-action-errors")).to_be_focused()
        page.get_by_label(
            "I understand that this permanently deletes content and retained versions"
        ).check()
        page.get_by_role("button", name="Permanently delete content", exact=True).click()
        outcome(page, "Trashed content permanently deleted.")
        assert copied["id"] not in api.files
        inspect(page, "renamed ü.txt")
        action(page, "move")
        page.get_by_label("Destination record", exact=True).select_option("OTHER")
        page.get_by_role("button", name="Move content", exact=True).click()
        outcome(page, "Content moved.")
        assert api.files["one"]["owner"]["id"] == "OTHER"
        expect(page.get_by_role("button", name="Inspect renamed ü.txt")).to_have_count(0)
        assert all(r["body"] is None for r in api.requests if r.get("method") == "DELETE")


def test_snapshot_capture_lists_pinned_versions_and_retirement_keeps_native_content(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        before = copy.deepcopy(api.files)
        page.get_by_role("button", name="Create snapshot", exact=True).click()
        expect(page.get_by_label("OpenMIS snapshot label")).to_be_focused()
        expect(page.get_by_label("OpenMIS snapshot label")).to_have_attribute(
            "aria-invalid", "true"
        )
        assert not api.requests
        page.get_by_label("OpenMIS snapshot label").fill("Before measurement ü")
        page.get_by_role("button", name="Create snapshot", exact=True).click()
        outcome(page, "Snapshot created.")
        expect(page.get_by_role("heading", name="Captured file versions")).to_be_visible()
        expect(page.locator(".snapshot-detail")).to_contain_text("content:1")
        assert api.requests[-1]["revision"] == '"owner:1"'
        api.files["one"]["version"] = "content:2"
        api.files["one"]["revision"] = "replacement:2"
        page.get_by_role("button", name="Refresh snapshots", exact=True).click()
        page.get_by_role("button", name="Open snapshot Before measurement ü", exact=True).click()
        expect(page.locator(".snapshot-detail")).to_contain_text("content:1")
        expect(page.locator(".snapshot-detail")).not_to_contain_text("content:2")
        expect(page.get_by_role("button", name="Remove snapshot group")).to_be_disabled()
        page.get_by_label("Remove this OpenMIS snapshot group", exact=True).check()
        page.get_by_role("button", name="Remove snapshot group").click()
        outcome(page, "Snapshot group removed. Retained file versions were kept.")
        assert not api.snapshots and len(api.entries) == 1
        assert len(api.files) == len(before)
        assert api.files["one"]["version"] == "content:2"
        assert api.requests[-1]["body"] is None


def test_lost_reply_pending_receipt_retry_readonly_and_zoom(bundle, page):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    with application(bundle) as state:
        api = start(page, state)
        inspect(page)
        page.get_by_label("OpenMIS description", exact=True).fill("Keep until completed")
        api.pending = True
        api.drop = True
        page.get_by_role("button", name="Save file annotations").click()
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_label("File action", exact=True)).to_be_disabled()
        expect(page.get_by_role("button", name="Active files", exact=True)).to_be_disabled()
        expect(page.get_by_text("OpenMIS file annotations saved.", exact=True)).to_have_count(0)
        assert api.requests[-1]["key"] == api.requests[-2]["key"]
        assert api.requests[-1]["body"] == api.requests[-2]["body"]
        assert "description" not in api.files["one"]
        api.finish_file()
        outcome(page, "OpenMIS file annotations saved.")
        assert len(api.receipts) == 1
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        page.get_by_role("button", name="Trash", exact=True).focus()
        page.keyboard.press("Enter")
        expect(page.get_by_role("heading", name="Trashed content")).to_be_visible()
        screenshot(page, "files-zoom.png")
        api.write_mode = "read_only"
        page.reload()
        expect(page.get_by_role("button", name="Inspect measurements ü.txt")).to_be_visible()
        inspect(page)
        expect(page.get_by_label("File action", exact=True)).to_have_count(0)
        expect(page.get_by_role("button", name="Create snapshot", exact=True)).to_have_count(0)
        assert not errors


def test_file_and_snapshot_paging_reset_folder_context_and_unavailable_is_not_empty(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        api.page_size = 1
        page.get_by_role("button", name="Refresh file list", exact=True).click()
        page.get_by_role("button", name="Next mutable files", exact=True).click()
        expect(page.get_by_role("button", name="Inspect measurements ü.txt")).to_have_count(0)
        page.get_by_role("button", name="Open folder Folder", exact=True).click()
        expect(page.get_by_role("button", name="Inspect inside.txt", exact=True)).to_be_visible()
        page.get_by_role("button", name="Up a file folder", exact=True).click()
        expect(
            page.get_by_role("button", name="Inspect measurements ü.txt", exact=True)
        ).to_be_visible()
        page.get_by_label("OpenMIS snapshot label").fill("Paged snapshot")
        page.get_by_role("button", name="Create snapshot", exact=True).click()
        outcome(page, "Snapshot created.")
        detail = page.locator(".snapshot-detail")
        expect(detail).to_contain_text("measurements ü.txt")
        expect(detail).not_to_contain_text("inside.txt")
        page.get_by_role("button", name="Next snapshot entries", exact=True).click()
        expect(detail).to_contain_text("inside.txt")
        expect(detail).not_to_contain_text("measurements ü.txt")
        page.get_by_role("button", name="First snapshot entries", exact=True).click()
        expect(detail).to_contain_text("measurements ü.txt")
        api.fail_listing = True
        page.get_by_role("button", name="Refresh file list", exact=True).click()
        expect(page.get_by_text("The requested action is unavailable.", exact=True)).to_be_visible()
        expect(page.get_by_text("No accessible entries on this page.", exact=True)).to_have_count(0)

        api.fail_listing = False
        long_name = "測" * 64 + ".txt"
        api.files["one"].update(name=long_name, logical_path="long folder/" * 40 + long_name)
        page.get_by_role("button", name="Refresh file list", exact=True).click()
        page.get_by_role("button", name=f"Inspect {long_name}", exact=True).focus()
        page.keyboard.press("Enter")
        expect(page.get_by_role("heading", name="OpenMIS annotations", exact=True)).to_be_visible()
        page.evaluate("document.documentElement.style.zoom='2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        screenshot(page, "files-long-path-zoom.png")
