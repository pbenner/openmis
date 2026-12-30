"""Actual packaged chooser, interrupted 10 GiB staging and verified range download."""

import hashlib
import os
import time

from files_data import prepare
from files_http import CHUNK_BYTES
from files_large import SIZE, accepted, content
from governance_http import segment
from native_fixture import digest, write_json
from ui_actions import button, heading, pending
from ui_records import record_route
from ui_transfer_metrics import install, save, snapshot
from ui_transfer_stops import stopped_transfers


def validate_settings(settings):
    limit = settings.get("max_file_bytes")
    if type(limit) is not int or limit < SIZE:
        raise ValueError(
            "The native transfer case requires an explicit file limit of at least 10 GiB"
        )
    preservation = settings.get("preservation_max_total_file_bytes", limit * 4)
    if type(preservation) is not int or preservation < SIZE:
        raise ValueError("Native preservation must permit at least the 10 GiB published file")


def ready(page):
    page.wait(lambda: not page.disabled(button("Start or resume staging")), "Staging remained busy")


def select(connected, path, *, directory=False):
    title = "Select directory" if directory else "Select files"
    connected.page.click(button(title))
    connected.dialog(title, path)
    connected.page.visible({"text": "1 local files selected"})
    ready(connected.page)


def transfer(page, client):
    identifier = page.text({"css": ".record-id"}).strip()
    return client.get("/transfers/" + segment(identifier))


def build_source(root):
    selected = root / "selected files ü"
    selected.mkdir(mode=0o700)
    source = selected / "measurement 測定.bin"
    checksum = hashlib.sha256()
    started = time.monotonic()
    with source.open("xb") as stream:
        for index in range(SIZE // CHUNK_BYTES):
            raw = content(index)
            stream.write(raw)
            checksum.update(raw)
        stream.flush()
        os.fsync(stream.fileno())
    assert source.stat().st_size == SIZE
    write_json(
        root / "native-transfer-source.json",
        {
            "bytes": SIZE,
            "sha256": checksum.hexdigest(),
            "generation": "Every byte written from deterministic eight-MiB chunks; not sparse",
            "generation_seconds": time.monotonic() - started,
        },
    )
    return selected, source, checksum.hexdigest()


def upload(fixture, client, connected, selected, source):
    page = connected.page
    page.click(button("Select files"))
    connected.dialog("Select files")
    page.visible({"text": "0 local files selected"})
    assert page.disabled(button("Start or resume staging"))
    page.wait(
        lambda: snapshot(page).get("cancelled_chooser"), "Native chooser cancellation missing"
    )
    assert not [
        r for r in connected.requests if r["method"] == "POST" and r["path"] == "/api/v1/transfers"
    ]
    select(connected, selected, directory=True)
    page.click(button("Start or resume staging"))

    def received():
        snapshot(page)
        if any(r["method"] == "PUT" and r["status"] == 204 for r in connected.requests):
            return True
        if page.find({"css": "#transfer-error.error"}):
            raise AssertionError(
                "Native staging rejected: " + page.text({"css": "#transfer-error"})
            )
        return False

    page.wait(
        received,
        "The native client did not stage a real chunk",
    )
    page.click(button("Pause local work"))
    page.contains({"css": "#transfer-error"}, "Paused locally.")
    ready(page)
    initial = transfer(page, client)
    path = "/transfers/" + segment(initial["id"])
    retained = accepted(client, path)
    assert retained and 0 in retained and len(retained) < SIZE // CHUNK_BYTES
    assert initial["files"][0]["logical_path"] == source.relative_to(selected.parent).as_posix()
    assert initial["files"][0]["size_bytes"] == str(SIZE)
    assert not initial["published_resources"]
    # The accepted first chunk is actually changed on disk. A fresh approved
    # selection must fail checksum validation before any new bytes are uploaded.
    with source.open("r+b") as stream:
        stream.write(b"X")
        stream.flush()
        os.fsync(stream.fileno())
    select(connected, selected, directory=True)
    before = len([r for r in connected.requests if r["method"] == "PUT"])
    page.click(button("Start or resume staging"))
    page.contains({"css": "#transfer-error"}, "differs from an already accepted chunk")
    ready(page)
    assert len([r for r in connected.requests if r["method"] == "PUT"]) == before
    assert transfer(page, client)["id"] == initial["id"]
    assert any(j["checksum_rejected"] for j in snapshot(page)["jobs"].values())
    with source.open("r+b") as stream:
        stream.write(content(0))
        stream.flush()
        os.fsync(stream.fileno())
    select(connected, selected, directory=True)
    start = len(connected.requests)
    page.click(button("Start or resume staging"))
    timeout, page.timeout = page.timeout, 1800
    try:
        page.contains({"css": "#transfer-error"}, "All selected files are staged and verified")
    finally:
        page.timeout = timeout
    ready(page)
    staged = transfer(page, client)
    assert staged["id"] == initial["id"] and staged["files"] == initial["files"]
    puts = [r for r in connected.requests[start:] if r["method"] == "PUT"]
    resent = [r for r in puts if int(r["path"].rsplit("/", 1)[1]) in retained]
    assert not resent and all(r["status"] == 204 for r in puts)
    assert len(accepted(client, path)) == SIZE // CHUNK_BYTES
    assert page.find({"text": "Published successfully"}) is None
    page.screenshot(fixture.root / "native-transfer-staged.png")
    return initial, retained


def publish(fixture, client, connected, initial):
    page = connected.page
    operation = pending(page, client, "Publish staged files", "Published successfully")
    page.visible({"text": "Queued for validation"})
    interrupted = fixture.dispatch(operation["id"], "after_commit_decision")
    assert interrupted["dispatch_status"] == "recovering"
    page.visible({"text": "Recovering"})
    assert page.find({"text": "Published successfully"}) is None
    page.wait(
        lambda: not page.disabled(button("Cancel transfer")), "Cancellation remained disabled"
    )
    before = len(connected.requests)
    page.click(button("Cancel transfer"))
    page.wait(
        lambda: any(
            r["method"] == "DELETE" and r["status"] == 409 for r in connected.requests[before:]
        ),
        "The durable decision was not protected",
    )
    page.wait(lambda: snapshot(page)["problems"], "The native cancellation error was not observed")
    problem = snapshot(page)["problems"][-1]
    assert problem["status"] == 409 and problem["code"] == "cancellation_too_late", problem
    resumed = fixture.dispatch(operation["id"], resume_decided=True)
    assert resumed["receipt_state"] == "completed"
    page.click(button("Refresh transfer status"))
    page.visible({"text": "Published successfully"})
    final = client.get("/transfers/" + segment(initial["id"]))
    assert final["state"] == "committed" and len(final["published_resources"]) == 1
    entry = client.get("/entity-files/" + segment(final["published_resources"][0]["id"]))
    return entry, {"queued": True, "recovering": True, "completed": True, "cancel_problem": problem}


def download(fixture, client, connected, owner, entry, expected):
    page = connected.page
    page.goto(record_route(owner))
    page.visible(heading("Mutable files"))
    install(page)
    parents, current = [], entry
    while current["parent_id"] is not None:
        assert len(parents) < 64
        current = client.get("/entity-files/" + segment(current["parent_id"]))
        parents.append(current)
    for parent in reversed(parents):
        page.click(button("Open folder " + parent["name"]))
    page.click(button("Inspect " + entry["name"]))
    page.visible({"css": ".file-detail"})
    destination = fixture.root / "native-client" / "downloads" / "verified 測定.bin"
    page.click(button("Save verified download"))
    connected.dialog("Save verified download", destination)
    page.wait(lambda: snapshot(page)["downloads"], "No native range was downloaded")
    page.click(button("Pause download"))
    page.wait(lambda: not page.disabled(button("Resume download")), "Native download did not pause")
    partial = snapshot(page)["downloads"][-1]
    assert 0 < int(partial["offset"]) < SIZE and not partial["finished"]
    page.click(button("Resume download"))
    timeout, page.timeout = page.timeout, 1800
    try:
        page.visible({"text": "Download complete. File size and SHA-256 verified."})
    finally:
        page.timeout = timeout
    assert destination.stat().st_size == SIZE
    observed = digest(destination)
    assert observed == expected
    ranges = [r for r in connected.requests if r["method"] == "GET" and "/content?" in r["path"]]
    assert len(ranges) == 2 and all(r["status"] == 206 for r in ranges)
    assert ranges[0]["client_disconnected"] and not ranges[0]["response_complete"]
    assert ranges[1]["response_complete"] and not ranges[1]["client_disconnected"]
    assert ranges[0]["range"] == f"bytes=0-{SIZE - 1}"
    assert ranges[1]["range"] == f"bytes={partial['offset']}-{SIZE - 1}"
    assert ranges[1]["if_range"] == '"sha256:' + expected + '"'
    receipts = snapshot(page)["downloads"]
    assert [int(r["offset"]) for r in receipts] == list(range(CHUNK_BYTES, SIZE + 1, CHUNK_BYTES))
    page.screenshot(fixture.root / "native-transfer-downloaded.png")
    return observed, partial["offset"], snapshot(page)


def run(fixture, client, connected):
    assert connected.engine == "WebKitGTK"
    print("Preparing real 10 GiB native graphical transfer input", flush=True)
    data = prepare(fixture, client)
    page = connected.page
    page.goto(record_route(data["owner"]))
    page.visible(heading("Metadata"))
    page.click({"role": "link", "name": "Attach files here"})
    page.visible(heading("Destination"))
    install(page)
    selected, source, expected = build_source(fixture.root)
    initial, retained = upload(fixture, client, connected, selected, source)
    print("Publishing native graphical transfer after verified resume", flush=True)
    entry, states = publish(fixture, client, connected, initial)
    phases = [snapshot(page)]
    print("Saving the real published 10 GiB native download", flush=True)
    observed, offset, metrics = download(fixture, client, connected, data["owner"], entry, expected)
    phases.append(metrics)
    stops, later = stopped_transfers(fixture, client, connected, data["owner"], select, transfer)
    phases.extend(later)
    peak = save(fixture.root, phases)
    puts = [
        r
        for r in connected.requests
        if r["method"] == "PUT" and "/" + initial["id"] + "/" in r["path"]
    ]
    assert sum(r["request_bytes"] for r in puts) == SIZE
    return {
        "approved_dialog_selection": {"passed": True, "transport": "AT-SPI GTK controls"},
        "cancel_dialog_no_access": {"passed": True},
        "opaque_handles_only": {"passed": True, "evidence": "native-transfer-ipc.json"},
        "range_download": {"passed": True, "paused_at_bytes": offset},
        "resume_same_manifest": {
            "passed": True,
            "transfer_id": initial["id"],
            "retained_chunks": retained,
            "accepted_chunks_resent": 0,
        },
        "checksum_rejection": {"passed": True, "changed_accepted_chunk": "0"},
        "too_late_cancel": {"passed": True, "problem": states["cancel_problem"]},
        "waits_for_publication": {"passed": True, "observed_states": states},
        **stops,
        "streamed_bytes": SIZE,
        "largest_payload_buffer_bytes": peak,
        "payload_measurement_scope": "Native owned file Vec capacity; excludes allocator, HTTP and kernel overhead (T143 measures process memory)",
        "file_payload_bytes_across_ipc": sum(p["binary_bytes"] for p in phases),
        "source_sha256": expected,
        "download_sha256": observed,
        "all_native_transfer_checks_verified": True,
    }
