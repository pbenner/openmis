"""Real WASM file panels, native availability, actions and pinned downloads."""

import json
import time

from files_crash import sha
from files_data import prepare
from files_dataset_states import DatasetStates
from files_lifecycle_observations import directory, path, upload
from governance_browser import Browser, browser
from governance_http import segment
from native_fixture import digest, write_json
from playwright.sync_api import expect


class PanelBrowser(Browser):
    def __init__(self, *args, **kwargs):
        self.commands = []
        super().__init__(*args, **kwargs)

    def observe_response(self, request, path, status, headers, body):
        if request.method in {"POST", "PATCH", "DELETE"} and (
            path.startswith(("/api/v1/entity-files", "/api/v1/snapshots"))
            or path.endswith("/snapshots")
        ):
            self.commands.append({"path": path, "status": status, "response": json.loads(body)})


def settle(b, fixture, client, button):
    previous = len(b.commands)
    b.page.get_by_role("button", name=button, exact=True).click()
    deadline = time.monotonic() + 30
    while len(b.commands) == previous:
        assert time.monotonic() < deadline, "No file command was submitted"
        b.page.wait_for_timeout(25)
    command = b.commands[-1]
    assert command["status"] == 202, command
    operation = command["response"]
    if operation["state"] == "queued":
        assert fixture.dispatch(operation["id"])["dispatch_status"] == "completed"
    receipt = client.get("/operations/" + segment(operation["id"]))
    assert receipt["state"] == "completed", receipt
    write_json(fixture.root / f"browser-file-operation-{len(b.commands)}.json", receipt)
    # Automatic receipt polling unlocks the editor after the actual completion.
    # A manual refresh control can disappear between observing and clicking it.
    expect(b.page.get_by_role("button", name="Active files", exact=True)).to_be_enabled()
    b.actions.append(button + " through the actual public mutation and worker")
    return receipt


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    original, replacement = b"A" * size, b"B" * size
    _, entries = upload(fixture, client, owner, {"measurement ü.bin": original})
    source = entries[0]
    folder = directory(fixture, client, owner, "destination ü")["result"]["value"]
    states = DatasetStates(fixture, client, data)
    try:
        states.prepare()
        with browser(fixture, browser_type=PanelBrowser, network_downloads=True) as b:
            page = b.page
            panels, available, actions = {}, {}, {}

            def open_owner():
                b.goto("/records/objects/id/" + segment(owner))
                expect(
                    page.get_by_role("heading", name="Mutable files", exact=True)
                ).to_be_visible()

            def inspect(entry):
                parents, current, seen = [], entry, {entry["id"]}
                while current["parent_id"] is not None:
                    parent_id = current["parent_id"]
                    assert parent_id not in seen and len(parents) < 64
                    seen.add(parent_id)
                    current = client.get(path(parent_id))
                    assert current["kind"] == "directory" and current["owner"] == entry["owner"]
                    assert current["state"] == entry["state"]
                    parents.append(current)
                open_owner()
                if entry["state"] == "trashed":
                    page.get_by_role("button", name="Trash", exact=True).click()
                for parent in reversed(parents):
                    page.get_by_role(
                        "button", name="Open folder " + parent["name"], exact=True
                    ).click()
                page.get_by_role("button", name="Inspect " + entry["name"], exact=True).click()
                expect(page.locator(".file-detail .record-id").first).to_have_text(entry["id"])

            for label, dataset in states.datasets.items():
                readback = states.observation(label)
                b.goto("/records/datasets/id/" + segment(dataset["id"]))
                panel = page.get_by_role("region", name="Dataset files", exact=True)
                expect(panel).to_be_visible()
                expect(panel.get_by_text("Loading registered files…", exact=True)).to_have_count(0)
                expect(
                    panel.get_by_role("link", name="Replace file content", exact=True)
                ).to_have_count(0)
                if label == "physical_dss":
                    expect(
                        panel.get_by_text(dataset["file"]["logical_path"], exact=True)
                    ).to_be_visible()
                    assert readback["download_status"] == 200
                    panels["immutable_dataset"] = {
                        "visible": True,
                        "matches_public_native_readback": sha(readback["download"])
                        == states.native[label]["sha256"],
                    }
                else:
                    message = panel.locator('[role="status"], [role="alert"]').all_text_contents()
                    message = " ".join(text for text in message if text.strip())
                    assert message and readback["download_status"] >= 400
                    expect(
                        panel.get_by_text("No registered files on this page.", exact=True)
                    ).to_have_count(0)
                    expect(
                        panel.get_by_role("link", name="Download using browser", exact=True)
                    ).to_have_count(0)
                    available[
                        {
                            "missing_bytes": "missing",
                            "archived_bytes": "archived",
                            "linked_dataset": "external",
                            "container_dataset": "container",
                        }[label]
                    ] = {"reported_as_empty": False, "success_shown": False, "message": message}
            inspect(client.get(path(source["id"])))
            expect(
                page.get_by_role("link", name="Replace file content", exact=True)
            ).to_be_visible()
            panels["mutable_file"] = {"visible": True, "matches_public_native_readback": True}
            history = client.get("/entities/objects/" + segment(owner) + "/history")["items"]
            expect(page.locator(".file-history ol li")).to_have_count(len(history))
            for record in history:
                expect(page.locator(".file-history")).to_contain_text(record["action"])
            panels["history"] = {"visible": True, "matches_public_native_readback": True}
            page.get_by_label("OpenMIS snapshot label", exact=True).fill("Original measurement ü")
            snapshot_receipt = settle(b, fixture, client, "Create snapshot")
            snapshot = snapshot_receipt["result"]["value"]
            snapshot_path = "/snapshots/" + segment(snapshot["id"])
            expect(
                page.get_by_role("heading", name="Captured file versions", exact=True)
            ).to_be_visible()
            snapshot_entries = client.get(snapshot_path + "/entries")["items"]
            assert len(snapshot_entries) == 1 and snapshot_entries[0]["file_id"] == source["id"]
            actions["create_snapshot"] = {
                "operation_state": snapshot_receipt["state"],
                "readback_matches": True,
            }
            source = client.get(path(source["id"]))
            upload(fixture, client, owner, {source["name"]: replacement}, replacement=source)
            for action, button, name in (
                ("rename", "Rename content", "renamed ü.bin"),
                ("move", "Move content", "renamed ü.bin"),
                ("copy", "Copy content", "copy ü.bin"),
                ("trash", "Move content to trash", None),
                ("restore", "Restore content", None),
            ):
                source = client.get(path(source["id"]))
                inspect(source)
                page.get_by_label("File action", exact=True).select_option(action)
                if name:
                    page.get_by_label("New file or directory name", exact=True).fill(name)
                if action == "move":
                    page.get_by_role(
                        "button", name="Choose folder destination ü", exact=True
                    ).click()
                receipt = settle(b, fixture, client, button)
                actual = client.get(path(receipt["result"]["value"]["id"]))
                assert actual == receipt["result"]["value"]
                expect(page.locator(".file-detail .record-id").first).to_have_text(actual["id"])
                actions[action] = {"operation_state": receipt["state"], "readback_matches": True}
                if action == "trash":
                    assert actual["state"] == "trashed"
                    expect(page.locator(".file-detail")).to_contain_text("Trashed")
                    panels["trash"] = {"visible": True, "matches_public_native_readback": True}
            inspect(client.get(path(folder["id"])))
            panels["directory"] = {"visible": True, "matches_public_native_readback": True}
            page.get_by_role(
                "button", name="Open snapshot Original measurement ü", exact=True
            ).click()
            selected = page.get_by_role("region", name="Selected snapshot", exact=True)
            expect(selected).to_contain_text(snapshot_entries[0]["file_version"])
            panels["snapshot"] = {"visible": True, "matches_public_native_readback": True}
            with page.expect_download() as downloaded:
                selected.get_by_role("link", name="Download using browser", exact=True).click()
            destination = fixture.root / "browser-pinned-original.bin"
            downloaded.value.save_as(destination)
            original_hash = digest(destination)
            assert original_hash == sha(original)
            actions["open_snapshot"] = {
                "operation_state": snapshot_receipt["state"],
                "readback_matches": True,
                "scope": "Read-only opening of the successfully created group",
            }
            selected.get_by_label("Remove this OpenMIS snapshot group", exact=True).check()
            retired = settle(b, fixture, client, "Remove snapshot group")
            expect(
                page.get_by_role("button", name="Open snapshot Original measurement ü", exact=True)
            ).to_have_count(0)
            assert client.request("GET", snapshot_path)[0] == 404
            actions["delete_snapshot"] = {
                "operation_state": retired["state"],
                "readback_matches": True,
            }
            b.capture("native-file-panels.png")
            return {
                "client": b.report(),
                "panels": panels,
                "availability": available,
                "actions": actions,
                "immutable_dataset": {"replace_action_available": False},
                "mutable_file": {"replace_action_available": True},
                "snapshot_download": {"sha256": original_hash},
                "original_file_sha256": sha(original),
                "replacement_file_sha256": sha(replacement),
                "file_commands": b.commands,
            }
    finally:
        states.restore()
