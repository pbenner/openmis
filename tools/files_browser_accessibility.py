"""Keyboard and zoom evidence from real search, file and transfer workflows."""

from files_browser import INSTRUMENTATION, FileBrowser
from files_browser_search import SearchBrowser, seed
from files_crash import sha
from files_lifecycle_observations import path, upload
from files_persistence import files_revision
from files_search_predicates import ready_search
from forms_accessibility import activate, enter
from forms_fixture import mutation
from governance_browser import browser
from governance_http import segment
from native_fixture import digest
from playwright.sync_api import expect


class AccessibleBrowser(FileBrowser, SearchBrowser):
    def observe_response(self, request, path, status, headers, body):
        FileBrowser.observe_response(self, request, path, status, headers, body)
        SearchBrowser.observe_response(self, request, path, status, headers, body)


MEASURE = """() => {
const visible=e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden';
const controls=[...document.querySelectorAll('input,textarea,select,button,a[href]')].filter(visible);
const unlabelled=controls.filter(e=>['INPUT','TEXTAREA','SELECT'].includes(e.tagName)
 && !e.labels?.length&&!e.getAttribute('aria-label')&&!e.getAttribute('aria-labelledby')).length;
const clipped=controls.filter(e=>{const r=e.getBoundingClientRect();return r.left<-.5||r.right>innerWidth+.5}).length;
return {unlabelled,clipped,horizontal:document.documentElement.scrollWidth>innerWidth+1,mouse:window.pointerActivations,scale:Number(getComputedStyle(document.documentElement).zoom)};
}"""


def run(fixture, client, _size):
    _data, records, prefix, _hidden = seed(fixture, client)
    owner = records[-1]["id"]
    owner_path = "/entities/objects/" + segment(owner)
    record_path = "/records/objects/id/" + segment(owner)
    name = "measurement_" + "Größe_測定_" * 12 + ".bin"
    raw = b"original keyboard snapshot"
    _, files = upload(fixture, client, owner, {name: raw})
    source = files[0]
    snapshot = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": "Keyboard snapshot ü"},
        files_revision(client, owner_path),
    )["result"]["value"]
    ready_search(client, {"kinds": ["objects"], "query": prefix})
    measures, actions = [], {}
    with browser(fixture, browser_type=AccessibleBrowser, network_downloads=True) as b:
        page = b.page
        page.add_init_script(
            INSTRUMENTATION
            + "window.pointerActivations=0;document.addEventListener('pointerdown',()=>window.pointerActivations++);document.addEventListener('click',e=>{if(e.detail)window.pointerActivations++});"
            + "document.addEventListener('DOMContentLoaded',()=>{document.documentElement.style.zoom='2'});"
        )

        def measure():
            observation = page.evaluate(MEASURE)
            assert (
                observation["unlabelled"] == observation["clipped"] == observation["mouse"] == 0
            ), observation
            assert not observation["horizontal"], observation
            assert observation["scale"] == 2, observation
            measures.append(observation)

        def completed(label):
            assert page.evaluate("window.pointerActivations") == 0
            actions[label] = {"completed": True, "mouse_events": 0}
            b.actions.append("Keyboard: " + label)

        b.goto("/records")
        expect(page.get_by_text("Search is ready.", exact=True)).to_be_visible()
        page.evaluate("document.documentElement.style.zoom='2'")
        enter(page, page.get_by_label("Identifier, code or name"), prefix)
        activate(page, page.get_by_role("button", name="Search records", exact=True))
        expect(page.get_by_role("button", name="Next results", exact=True)).to_be_enabled()
        completed("set_filter")
        measure()
        activate(page, page.get_by_role("button", name="Next results", exact=True))
        expect(page.get_by_role("link", name=records[-1]["code"], exact=True)).to_be_visible()
        completed("page_results")
        activate(page, page.get_by_role("link", name=records[-1]["code"], exact=True))
        expect(page.get_by_role("heading", name=records[-1]["code"], exact=True)).to_be_visible()
        completed("open_record")
        activate(page, page.get_by_role("link", name=records[0]["id"], exact=True))
        expect(page.get_by_role("heading", name=records[0]["code"], exact=True)).to_be_visible()
        completed("follow_relationship")
        activate(page, page.get_by_role("link", name="Return to original record", exact=True))
        expect(page.get_by_role("heading", name=records[-1]["code"], exact=True)).to_be_visible()
        activate(page, page.get_by_role("button", name="Inspect " + name, exact=True))
        expect(page.locator(".file-detail .record-id").first).to_have_text(source["id"])
        activate(page, page.get_by_role("button", name="Save file annotations", exact=True))
        expect(page.locator("#file-action-errors")).to_be_focused()
        activate(page, page.locator("#file-action-errors a"))
        expect(page.get_by_label("OpenMIS description", exact=True)).to_be_focused()
        page.keyboard.press("Tab")
        outline = page.locator(":focus").evaluate(
            "e=>({style:getComputedStyle(e).outlineStyle,width:parseFloat(getComputedStyle(e).outlineWidth)})"
        )
        assert outline["style"] != "none" and outline["width"] > 0
        rendered = page.locator(".file-detail h4.file-path")
        expect(rendered).to_have_text("/" + name)
        assert rendered.evaluate("e=>e.scrollWidth<=e.clientWidth+1")
        measure()
        activate(
            page, page.get_by_role("button", name="Open snapshot Keyboard snapshot ü", exact=True)
        )
        selected = page.get_by_role("region", name="Selected snapshot", exact=True)
        expect(selected).to_contain_text(source["id"])
        assert client.get("/snapshots/" + segment(snapshot["id"]))["label"] == "Keyboard snapshot ü"
        completed("open_snapshot")
        with page.expect_download() as downloading:
            activate(page, selected.get_by_role("link", name="Download using browser", exact=True))
        downloaded = fixture.root / "keyboard-snapshot.bin"
        downloading.value.save_as(downloaded)
        assert digest(downloaded) == sha(raw)
        completed("download")
        measure()

        def select_files(name, contents):
            # The chooser is opened with Enter. Supplying its OS selection is
            # automation of the dialog, not a pointer action inside the app.
            with page.expect_file_chooser() as selecting:
                activate(page, page.get_by_label("Select files", exact=True))
            selecting.value.set_files(
                [{"name": name, "mimeType": "application/octet-stream", "buffer": contents}]
            )
            expect(page.get_by_text("1 local files selected", exact=True)).to_be_visible()

        activate(page, page.get_by_role("link", name="Attach files here", exact=True))
        expect(page.get_by_role("heading", name="Destination", exact=True)).to_be_visible()
        contents = b"K" * (8_388_608 + 7)
        select_files("keyboard upload ü.bin", contents)
        completed("select_files")
        measure()
        b.drop_first_chunk = True
        activate(page, page.get_by_role("button", name="Start or resume staging", exact=True))
        expect(page.locator("#transfer-error")).to_contain_text("server could not be reached")
        completed("upload")
        announced = page.locator("#transfer-error").evaluate(
            "e=>e.getAttribute('role')==='alert'||['polite','assertive'].includes(e.getAttribute('aria-live'))"
        )
        assert announced
        activate(page, page.get_by_role("button", name="Start or resume staging", exact=True))
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        puts = [r for r in b.file_requests if r["method"] == "PUT"]
        assert (
            len(puts) == 2
            and puts[0]["path"].endswith("/chunks/0")
            and puts[1]["path"].endswith("/chunks/1")
        )
        completed("resume")
        activate(page, page.get_by_role("button", name="Publish staged files", exact=True))
        expect(page.locator("#transfer-error")).to_contain_text("Publication submitted.")
        operation = next(r for r in reversed(b.file_requests) if r["path"].endswith("/finalize"))[
            "response"
        ]["id"]
        assert fixture.dispatch(operation)["dispatch_status"] == "completed"
        expect(page.get_by_text("Published successfully", exact=True)).to_be_visible()
        receipt = client.get("/operations/" + segment(operation))
        assert receipt["state"] == "completed"
        resource = receipt["result"]["value"]["published_resources"][0]
        entry = client.get(path(resource["id"]))
        status, _, downloaded = client.raw(
            "GET", path(entry["id"]) + "/content?version=" + segment(entry["version"])
        )
        assert status == 200 and downloaded == contents
        b.goto(record_path)
        page.evaluate("document.documentElement.style.zoom='2'")
        activate(page, page.get_by_role("link", name="Attach files here", exact=True))
        select_files("keyboard cancelled ü.bin", b"cancelled before publication")
        activate(page, page.get_by_role("button", name="Start or resume staging", exact=True))
        expect(page.locator("#transfer-error")).to_contain_text(
            "All selected files are staged and verified"
        )
        activate(page, page.get_by_role("button", name="Cancel transfer", exact=True))
        expect(page.get_by_text("Cancelled before publication", exact=True)).to_be_visible()
        created = next(r for r in reversed(b.file_requests) if r["path"] == "/api/v1/transfers")[
            "response"
        ]["result"]["value"]
        final = client.get("/transfers/" + segment(created["id"]))
        assert final["state"] == "cancelled" and not final["published_resources"]
        completed("cancel")
        measure()
        b.capture("native-keyboard-files-zoom.png")
        return {
            "client": b.report(),
            "keyboard": actions,
            "labels": {"unlabelled_controls": sum(m["unlabelled"] for m in measures)},
            "focus": {
                "visible": True,
                "error_summary_focused": True,
                "error_link_targets_control": True,
            },
            "zoom": {
                "scale": "2",
                "clipped_controls": sum(m["clipped"] for m in measures),
                "horizontal_page_scroll": any(m["horizontal"] for m in measures),
            },
            "long_unicode_paths": {"readable": True},
            "progress": {"announced": announced},
            "measurements": measures,
            "file_requests": b.file_requests,
        }
