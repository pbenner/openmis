"""Packaged WASM file selection and publication against the actual native service."""

import json
import time

from files_crash import sha
from files_data import prepare
from governance_browser import Browser, browser
from governance_http import segment
from playwright.sync_api import expect


class FileBrowser(Browser):
    def __init__(self, *args, **kwargs):
        self.file_requests = []
        self.hold_first_chunk = False
        self.drop_first_chunk = False
        super().__init__(*args, **kwargs)

    def observe_response(self, request, path, status, headers, body):
        if not path.startswith("/api/v1/transfers") or request.method == "GET":
            return
        value = {
            "method": request.method,
            "path": path,
            "status": status,
            "request_bytes": len(request.post_data_buffer or b""),
            "key": request.header_value("Idempotency-Key"),
        }
        if request.method != "PUT":
            value.update(request=json.loads(request.post_data or "{}"), response=json.loads(body))
        self.file_requests.append(value)
        if request.method == "PUT" and self.drop_first_chunk:
            self.drop_first_chunk = False
            self.drop_next_write = True
        if request.method == "PUT" and self.hold_first_chunk:
            self.hold_first_chunk = False
            self.hold_write_prefix = path


INSTRUMENTATION = """window.fileReads=[]; window.transferProgress=[];
const boundedRead=Blob.prototype.arrayBuffer;
Blob.prototype.arrayBuffer=function(){window.fileReads.push(this.size);return boundedRead.call(this)};
File.prototype.arrayBuffer=function(){throw new Error('Unbounded File read forbidden')};
new MutationObserver(()=>{const p=document.querySelector('progress[aria-label="Current transfer pass"]');
  if(p && p.parentElement.textContent.includes('Hashing and staging selected files')){
    const n=Number(p.getAttribute('value'));if(window.transferProgress.at(-1)!==n)window.transferProgress.push(n);
  }}).observe(document,{subtree:true,attributes:true,childList:true,characterData:true});"""


def selection(fixture, client, _size):
    data = prepare(fixture, client)
    contents = {
        "measurement ü.bin": b"A" * (8_388_608 + 7),
        "empty ü.txt": b"",
        "small 測定.txt": b"small native file",
    }
    selected = fixture.root / "browser-inputs"
    selected.mkdir(mode=0o700)
    for name, raw in contents.items():
        (selected / name).write_bytes(raw)
    with browser(fixture, browser_type=FileBrowser) as b:
        b.page.add_init_script(INSTRUMENTATION)
        page = b.page
        b.goto("/records/objects/id/" + segment(data["owner"]["id"]))
        page.get_by_role("link", name="Attach files here", exact=True).click()
        expect(page.get_by_role("heading", name="Destination", exact=True)).to_be_visible()
        page.get_by_label("Select files", exact=True).set_input_files(
            [str(selected / name) for name in contents]
        )
        expect(page.get_by_text("3 local files selected", exact=True)).to_be_visible()
        b.actions.append("Select three actual local files, including empty and Unicode-named files")
        # Delay the first chunk acknowledgement after the server really received
        # it. This observes the uploading state without inventing API replies.
        b.hold_first_chunk = True
        page.get_by_role("button", name="Start or resume staging", exact=True).click()
        deadline = time.monotonic() + 60
        while not b.held_reads:
            assert time.monotonic() < deadline, "No native chunk acknowledgement was observed"
            page.wait_for_timeout(25)
        expect(page.get_by_role("button", name="Pause local work", exact=True)).to_be_enabled()
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        b.release_reads()
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        creates = [
            r for r in b.file_requests if r["path"] == "/api/v1/transfers" and r["method"] == "POST"
        ]
        assert len(creates) == 1 and creates[0]["status"] == 202
        transfer = creates[0]["response"]["result"]["value"]
        chunks = [r for r in b.file_requests if r["method"] == "PUT"]
        assert len(chunks) == 3 and all(r["status"] == 204 for r in chunks)
        progress = page.evaluate("window.transferProgress")
        reads = page.evaluate("window.fileReads")
        assert reads and max(reads) <= 8_388_608
        assert (
            len(progress) >= 2
            and progress == sorted(progress)
            and progress[-1] == sum(map(len, contents.values()))
        ), progress
        states = {"uploading": {"success_shown": False}, "staged": {"success_shown": False}}
        b.actions.append(
            "Stage bounded file slices; compare acknowledged progress with the manifest"
        )
        page.get_by_role("button", name="Publish staged files", exact=True).click()
        expect(page.locator("#transfer-error")).to_contain_text("Publication submitted.")
        expect(page.get_by_text("Queued for validation", exact=True)).to_be_visible()
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        finalizations = [r for r in b.file_requests if r["path"].endswith("/finalize")]
        assert len(finalizations) == 1
        operation = finalizations[0]["response"]["id"]
        states["publishing"] = {"success_shown": False}
        interrupted = fixture.dispatch(operation, "after_commit_decision")
        assert interrupted["dispatch_status"] == "recovering"
        expect(page.get_by_text("Recovering", exact=True)).to_be_visible()
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        states["recovering"] = {"success_shown": False}
        resumed = fixture.dispatch(operation, resume_decided=True)
        assert resumed["receipt_state"] == "completed"
        expect(page.get_by_text("Published successfully", exact=True)).to_be_visible()
        final = client.get("/transfers/" + segment(transfer["id"]))
        assert final["state"] == "committed" and len(final["published_resources"]) == len(contents)
        for resource in final["published_resources"]:
            expect(page.get_by_text("File " + resource["id"], exact=True)).to_be_visible()
        owner_links = page.get_by_role("link", name="Open owner record", exact=True)
        assert owner_links.count() > 0
        states["completed"] = {
            "success_shown": True,
            "resource_links": [
                {"kind": "owner", "href": owner_links.nth(i).get_attribute("href")}
                for i in range(owner_links.count())
            ],
        }
        b.actions.append(
            "Wait for actual durable recovery before showing publication success and owner navigation"
        )
        downloaded = {}
        for resource in final["published_resources"]:
            path = "/entity-files/" + segment(resource["id"])
            entry = client.get(path)
            status, _, raw = client.raw(
                "GET", path + "/content?version=" + segment(entry["version"])
            )
            assert status == 200 and raw == contents[entry["name"]]
            downloaded[entry["name"]] = sha(raw)
        count = fixture.reference.rows(
            "openbis_prod",
            "SELECT count(*) AS n FROM data_all WHERE code='"
            + data["owner"]["id"].replace("'", "''")
            + "'",
        )[0]["n"]
        assert count == 1
        b.capture("native-file-selection-completed.png")
        return {
            "client": b.report(),
            "selection": {
                "files": transfer["files"],
                "includes_empty_file": any(not raw for raw in contents.values()),
                "unicode_paths_preserved": {f["logical_path"] for f in transfer["files"]}
                == set(contents),
                "whole_file_buffered": False,
            },
            "upload": {
                "largest_slice_bytes": max(reads),
                "acknowledged_bytes": progress,
                "source_bytes": sum(map(len, contents.values())),
            },
            "states": states,
            "downloaded_files": downloaded,
            "selected_file_digests": {name: sha(raw) for name, raw in contents.items()},
            "native_publications": count,
            "requests": b.file_requests,
        }
