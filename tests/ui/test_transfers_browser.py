"""Real WASM transfer interaction checks using controlled public HTTP responses."""

import hashlib
import threading
from urllib.parse import urlsplit

import pytest
import test_browser
from browser_transfers import CHUNK, Transfers
from playwright.sync_api import expect
from test_browser import application, screenshot, sign_in

bundle = test_browser.bundle
page = test_browser.page
pytestmark = pytest.mark.integration


@pytest.fixture(autouse=True)
def verify_browser_boundaries(page):
    errors, requests = [], []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("request", lambda request: requests.append(request.url))
    yield
    assert errors == []
    assert all(urlsplit(url).hostname == "127.0.0.1" for url in requests)


def start(page, state):
    state.record_forms = Transfers()
    page.add_init_script("""window.fileReads=[];
        const read=Blob.prototype.arrayBuffer;
        Blob.prototype.arrayBuffer=function(){window.fileReads.push(this.size);return read.call(this)};
        File.prototype.arrayBuffer=function(){throw new Error('Unbounded File read forbidden')};""")
    sign_in(page, state)
    page.goto(state.origin + "/records/objects/id/OWNER")
    page.get_by_role("link", name="Attach files here", exact=True).click()
    expect(page.get_by_role("heading", name="Destination", exact=True)).to_be_visible()
    return state.record_forms


def select(page, big=True):
    files = [{"name": "empty ü.txt", "mimeType": "text/plain", "buffer": b""}]
    files.append(
        {
            "name": "measurement ü.bin",
            "mimeType": "application/octet-stream",
            "buffer": b"x" * (CHUNK + 7 if big else 17),
        }
    )
    page.get_by_label("Select files", exact=True).set_input_files(files)


def stage(page):
    page.get_by_role("button", name="Start or resume staging", exact=True).click()


def test_lost_chunk_resume_reload_and_publication_outcome_are_bounded(bundle, page):
    with application(bundle, prefix="/relocated/api/v1/") as state:
        api = start(page, state)
        api.drop_chunk = 0
        select(page)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text("server could not be reached")
        assert api.puts == [("transfer-1", 0, CHUNK)]
        page.reload()
        select(page)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert api.puts == [("transfer-1", 0, CHUNK), ("transfer-1", 1, 7)]
        assert max(page.evaluate("window.fileReads")) <= CHUNK
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        page.get_by_role("button", name="Publish staged files", exact=True).click()
        expect(page.get_by_text("Publishing; final outcome is pending", exact=True)).to_be_visible()
        api.too_late = True
        page.get_by_role("button", name="Cancel transfer", exact=True).click()
        expect(page.locator("#transfer-error")).to_contain_text("requested action is unavailable")
        expect(page.get_by_text("Cancelled before publication", exact=True)).to_have_count(0)
        api.finish()
        expect(page.get_by_text("Published successfully", exact=True)).to_be_visible()
        expect(page.get_by_text("File published-one", exact=True)).to_be_visible()
        assert (
            page.evaluate(
                "Object.keys(sessionStorage).filter(k=>k.startsWith('openmis.transfer.'))"
            )
            == []
        )
        screenshot(page, "transfer-published.png")


def test_lost_creation_retry_keeps_request_key_and_reselected_content_must_match(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        api.drop_create = True
        select(page, False)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text("server could not be reached")
        page.reload()
        select(page, False)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert api.transfer_requests[0] == api.transfer_requests[1]
        assert len(api.transfers) == 1
        page.get_by_label("Select files", exact=True).set_input_files(
            [
                {"name": "empty ü.txt", "mimeType": "text/plain", "buffer": b""},
                {
                    "name": "measurement ü.bin",
                    "mimeType": "application/octet-stream",
                    "buffer": b"y" * 17,
                },
            ]
        )
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "differs from an already accepted chunk"
        )
        assert len(api.puts) == 1
        page.get_by_role("button", name="Cancel transfer", exact=True).click()
        expect(page.get_by_text("Cancelled before publication", exact=True)).to_be_visible()
        assert api.transfer_requests[-1]["body"] is None


def test_dataset_registration_reuses_typed_metadata_and_replacement_pins_revision(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        page.goto(state.origin + "/records/objects/id/OWNER")
        page.get_by_role("link", name="Register dataset files").click()
        page.get_by_label("Exact dataset type code").fill("MEASUREMENT")
        page.get_by_role("button", name="Load dataset metadata").click()
        page.get_by_role("button", name="Confirm dataset metadata").click()
        expect(page.locator("#transfer-metadata-errors")).to_be_focused()
        page.get_by_label("Measurement score · Größe 測定", exact=True).fill("9007199254740993")
        page.get_by_role("button", name="Confirm dataset metadata").click()
        select(page, False)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        target = api.transfers["transfer-1"]["target"]
        assert target["kind"] == "dataset_registration"
        assert target["properties"]["QUALITY_SCORE"] == {
            "kind": "integer",
            "value": "9007199254740993",
        }
        page.goto(state.origin + "/records/objects/id/OWNER")
        page.get_by_role("button", name="Inspect measurements ü.txt").click()
        page.get_by_role("link", name="Replace file content").click()
        page.get_by_label("Select files", exact=True).set_input_files(
            {"name": "replacement.bin", "mimeType": "application/octet-stream", "buffer": b"new"}
        )
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert api.transfers["transfer-2"]["target"] == {
            "kind": "entity_file_replacement",
            "file_id": "one",
            "expected_revision": "file:1",
        }


def prepare_download(page, state):
    api = start(page, state)
    page.add_init_script("""window.showSaveFilePicker=async()=>{
      const root=await navigator.storage.getDirectory();
      window.savedHandle=await root.getFileHandle('download.bin',{create:true});
      if(window.seedFile){const w=await window.savedHandle.createWritable();await w.write('prior');await w.close();}
      return window.savedHandle;
    };""")
    page.goto(state.origin + "/records/objects/id/OWNER")
    page.get_by_role("button", name="Inspect measurements ü.txt").click()
    return api


def test_ranged_download_resumes_verifies_and_pins_content_version(bundle, page):
    with application(bundle) as state:
        api = prepare_download(page, state)
        api.download_content_type = "application/octet-stream; charset=utf-8"
        api.download_fail = CHUNK
        page.get_by_role("button", name="Save verified download").click()
        expect(page.get_by_text("Download incomplete.", exact=False)).to_be_visible()
        expect(page.get_by_role("button", name="Resume download")).to_be_enabled()
        page.get_by_role("button", name="Resume download").click()
        expect(
            page.get_by_text("Download complete. File size and SHA-256 verified.", exact=True)
        ).to_be_visible()
        saved = page.evaluate(
            """async()=>{const f=await window.savedHandle.getFile();const h=await crypto.subtle.digest('SHA-256',await Blob.prototype.arrayBuffer.call(f));return {size:f.size,hash:Array.from(new Uint8Array(h),b=>b.toString(16).padStart(2,'0')).join('')}}"""
        )
        assert saved == {"size": len(api.content), "hash": hashlib.sha256(api.content).hexdigest()}
        assert [r["range"] for r in api.downloads] == [
            f"bytes=0-{CHUNK - 1}",
            f"bytes={CHUNK}-{len(api.content) - 1}",
            f"bytes={CHUNK}-{len(api.content) - 1}",
        ]
        assert all(r["version"] == "content:1" for r in api.downloads)
        assert api.downloads[1]["if_range"] == f'"sha256:{saved["hash"]}"'
        screenshot(page, "transfer-download-resume.png")


def test_download_checksum_mismatch_discards_temporary_write_and_does_not_claim_success(
    bundle, page
):
    with application(bundle) as state:
        api = prepare_download(page, state)
        api.download_corrupt = True
        page.evaluate("window.seedFile=true")
        page.get_by_role("button", name="Save verified download").click()
        expect(page.get_by_text("Download incomplete.", exact=False)).to_be_visible()
        expect(
            page.get_by_text("Download complete. File size and SHA-256 verified.", exact=True)
        ).to_have_count(0)
        expect(page.get_by_role("button", name="Resume download")).to_be_disabled()
        assert page.evaluate("async()=> (await window.savedHandle.getFile()).text()") == "prior"


def test_empty_files_can_publish_and_lost_finalize_reply_keeps_original_intent(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        page.get_by_label("Select files", exact=True).set_input_files(
            {"name": "empty.bin", "mimeType": "application/octet-stream", "buffer": b""}
        )
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert api.puts == []
        api.drop_finalize = True
        page.get_by_role("button", name="Publish staged files", exact=True).click()
        expect(page.get_by_text("Publishing; final outcome is pending", exact=True)).to_be_visible()
        request = api.transfer_requests[-1]
        assert request["body"]["file_checksums"][0]["sha256"] == hashlib.sha256(b"").hexdigest()
        page.reload()
        expect(page.get_by_text("Publishing; final outcome is pending", exact=True)).to_be_visible()
        assert api.transfer_requests[-1] == request
        api.finish()
        expect(page.get_by_text("Published successfully", exact=True)).to_be_visible()


def test_resume_without_local_journal_pages_accepted_chunks_and_keeps_paths(bundle, page, tmp_path):
    with application(bundle) as state:
        api = start(page, state)
        directory = tmp_path / "Measurements ü"
        directory.mkdir()
        for i in range(27):
            name = f"file-{i:02}.txt" if i < 26 else "file-26-" + "long-measurement-" * 10 + "ü.txt"
            (directory / name).write_bytes(f"data-{i}".encode())
        page.get_by_label("Select directory", exact=True).set_input_files(directory)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert len(api.puts) == 27
        paths = {f["logical_path"] for f in api.transfers["transfer-1"]["files"]}
        assert all(p.startswith("Measurements ü/") for p in paths)
        page.evaluate("sessionStorage.clear()")
        page.reload()
        page.get_by_label("Select directory", exact=True).set_input_files(directory)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert len(api.puts) == 27
        page.get_by_text("Transfer file manifest", exact=True).click()
        expect(page.get_by_role("button", name="Next manifest files")).to_be_enabled()
        page.get_by_role("button", name="Next manifest files").click()
        expect(page.locator(".file-list li")).to_have_count(2)
        page.evaluate("document.documentElement.style.zoom='2'")
        expect(page.get_by_role("button", name="Cancel transfer", exact=True)).to_be_visible()
        assert page.evaluate(
            "document.documentElement.scrollWidth <= document.documentElement.clientWidth"
        )
        screenshot(page, "transfer-directory-zoom.png")


def test_download_empty_content_and_browser_manager_fallback_are_truthful(bundle, page):
    with application(bundle) as state:
        api = prepare_download(page, state)
        api.content = b""
        api.files["one"]["size_bytes"] = "0"
        page.get_by_role("button", name="Reload file and discard unsaved edits").click()
        page.get_by_role("button", name="Save verified download").click()
        expect(
            page.get_by_text("Download complete. File size and SHA-256 verified.", exact=True)
        ).to_be_visible()
        assert api.downloads[-1]["range"] is None
        assert page.evaluate("async()=> (await window.savedHandle.getFile()).size") == 0
        page.evaluate("window.showSaveFilePicker=undefined")
        page.get_by_role("button", name="Reload file and discard unsaved edits").click()
        expect(page.get_by_role("button", name="Save verified download")).to_have_count(0)
        expect(
            page.get_by_text("This browser uses its download manager.", exact=False)
        ).to_be_visible()
        with page.expect_download():
            page.get_by_role("link", name="Download using browser", exact=True).click()
        expect(
            page.get_by_text("completion has not been verified by OpenMIS.", exact=False)
        ).to_be_visible()


def test_pause_finishes_only_current_chunk_then_cancel_retains_no_published_claim(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        started, release = threading.Event(), threading.Event()
        api.put_delay = (started, release)
        select(page)
        stage(page)
        assert started.wait(5)
        page.get_by_role("button", name="Pause local work", exact=True).click()
        release.set()
        expect(page.locator("#transfer-error")).to_contain_text("Paused locally")
        assert api.puts == [("transfer-1", 0, CHUNK)]
        expect(page.get_by_role("button", name="Cancel transfer", exact=True)).to_be_enabled()
        page.get_by_role("button", name="Cancel transfer", exact=True).click()
        expect(page.get_by_text("Cancelled before publication", exact=True)).to_be_visible()
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        expect(
            page.get_by_role("button", name="Start or resume staging", exact=True)
        ).to_be_disabled()


def test_download_cancel_during_range_discards_partial_output(bundle, page):
    with application(bundle) as state:
        api = prepare_download(page, state)
        started, release = threading.Event(), threading.Event()
        api.download_delay = (CHUNK, started, release)
        page.evaluate("window.seedFile=true")
        page.get_by_role("button", name="Save verified download").click()
        assert started.wait(5)
        page.get_by_role("button", name="Cancel download", exact=True).click()
        release.set()
        expect(
            page.get_by_text("Download cancelled. The temporary write was discarded.", exact=True)
        ).to_be_visible()
        expect(page.get_by_role("button", name="Resume download")).to_be_disabled()
        assert page.evaluate("async()=> (await window.savedHandle.getFile()).text()") == "prior"


def test_expired_transfer_offers_new_intent_and_readonly_mode_cannot_stage(bundle, page):
    with application(bundle) as state:
        api = start(page, state)
        select(page, False)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        api.transfers["transfer-1"]["state"] = "expired"
        page.get_by_role("button", name="Refresh transfer status").click()
        expect(
            page.get_by_text("Staging expired; start a new transfer", exact=True)
        ).to_be_visible()
        expect(
            page.get_by_role("button", name="Start or resume staging", exact=True)
        ).to_be_disabled()
        page.get_by_role("link", name="Start a new transfer", exact=True).click()
        select(page, False)
        stage(page)
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        assert len(api.transfers) == 2
        assert api.transfer_requests[0]["key"] != api.transfer_requests[1]["key"]
        api.write_mode = "read_only"
        page.reload()
        expect(page.get_by_label("Select files", exact=True)).to_be_disabled()
        expect(page.get_by_role("button", name="Publish staged files", exact=True)).to_be_disabled()
        expect(page.get_by_role("button", name="Cancel transfer", exact=True)).to_be_disabled()
