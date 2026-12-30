"""Native browser retry, cancellation, revocation and evaluated expiry outcomes."""

from files_browser import INSTRUMENTATION, FileBrowser
from files_crash import sha
from files_data import prepare
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect


def run(fixture, client, _size):
    data = prepare(fixture, client)
    owner_path = "/records/objects/id/" + segment(data["owner"]["id"])
    with browser(fixture, browser_type=FileBrowser) as b:
        page = b.page
        page.add_init_script(INSTRUMENTATION)

        def begin(name, raw):
            b.goto(owner_path)
            page.get_by_role("link", name="Attach files here", exact=True).click()
            page.get_by_label("Select files", exact=True).set_input_files(
                [{"name": name, "mimeType": "application/octet-stream", "buffer": raw}]
            )
            page.get_by_role("button", name="Start or resume staging", exact=True).click()

        def staged():
            expect(page.locator("#transfer-error")).to_contain_text(
                "All selected files are staged and verified"
            )
            return next(
                r
                for r in reversed(b.file_requests)
                if r["path"] == "/api/v1/transfers" and r["method"] == "POST"
            )

        def cancel():
            page.get_by_role("button", name="Cancel transfer", exact=True).click()
            expect(page.get_by_text("Cancelled before publication", exact=True)).to_be_visible()
            expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)

        def publish(decided=False):
            page.get_by_role("button", name="Publish staged files", exact=True).click()
            expect(page.locator("#transfer-error")).to_contain_text("Publication submitted.")
            expect(page.get_by_text("Queued for validation", exact=True)).to_be_visible()
            queued = next(r for r in reversed(b.file_requests) if r["path"].endswith("/finalize"))
            operation = queued["response"]["id"]
            if decided:
                interrupted = fixture.dispatch(operation, "after_commit_decision")
                assert interrupted["dispatch_status"] == "recovering"
                expect(page.get_by_text("Recovering", exact=True)).to_be_visible()
                page.get_by_role("button", name="Cancel transfer", exact=True).click()
                expect(page.locator("#transfer-error")).to_contain_text(
                    "already has a durable decision and cannot be cancelled"
                )
                expect(page.get_by_text("Cancelled before publication", exact=True)).to_have_count(
                    0
                )
                result = fixture.dispatch(operation, resume_decided=True)
            else:
                result = fixture.dispatch(operation)
            assert result["dispatch_status"] == "completed", result
            assert client.get("/operations/" + segment(operation))["state"] == "completed"
            expect(page.get_by_text("Published successfully", exact=True)).to_be_visible()
            return operation

        source = b"R" * (8_388_608 + 7)
        b.drop_first_chunk = True
        begin("resumed ü.bin", source)
        expect(page.locator("#transfer-error")).to_contain_text("server could not be reached")
        expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        assert page.get_by_label("Select files", exact=True).evaluate("e => e.files.length") == 1
        created = next(r for r in b.file_requests if r["path"] == "/api/v1/transfers")
        transfer = created["response"]["result"]["value"]
        first = client.get("/transfers/" + segment(transfer["id"]))
        assert first["received_chunks"] == "1", first
        puts = [r for r in b.file_requests if r["method"] == "PUT"]
        assert len(puts) == 1 and puts[0]["path"].endswith("/chunks/0")
        page.get_by_role("button", name="Start or resume staging", exact=True).click()
        resumed = staged()
        assert resumed == created
        puts = [r for r in b.file_requests if r["method"] == "PUT"]
        assert len(puts) == 2 and puts[1]["path"].endswith("/chunks/1")
        assert any(r["method"] == "GET" and "/chunks" in r["path"] for r in b.requests)
        publication = publish()
        final = client.get("/transfers/" + segment(transfer["id"]))
        assert len(final["published_resources"]) == 1
        path = "/entity-files/" + segment(final["published_resources"][0]["id"])
        entry = client.get(path)
        status, _, downloaded = client.raw(
            "GET", path + "/content?version=" + segment(entry["version"])
        )
        assert status == 200 and downloaded == source
        b.actions.append(
            "Resume after a lost real chunk acknowledgement without resending the accepted chunk"
        )

        begin("cancel-before ü.bin", b"cancel before decision")
        created_cancel = staged()["response"]["result"]["value"]
        cancel()
        cancelled = client.get("/transfers/" + segment(created_cancel["id"]))
        assert cancelled["state"] == "cancelled" and not cancelled["published_resources"]
        begin("cancel-after ü.bin", b"commit despite late cancellation")
        late = staged()["response"]["result"]["value"]
        late_operation = publish(decided=True)
        assert client.get("/transfers/" + segment(late["id"]))["state"] == "committed"
        b.actions.append(
            "Observe cancellation before decision and completion after too-late cancellation"
        )

        begin("revoked ü.bin", b"private staged local input")
        revoked = staged()["response"]["result"]["value"]
        fixture.permission_fault()
        try:
            status, rejection = client.request("GET", "/transfers/" + segment(revoked["id"]))
            assert status in (403, 404) and "target" not in rejection
            page.get_by_role("button", name="Refresh transfer status", exact=True).click()
            expect(page.locator("#transfer-error")).to_contain_text(rejection["detail"])
            expect(page.get_by_text("Published successfully", exact=True)).to_have_count(0)
        finally:
            fixture.permission_fault(restore=True)
        page.get_by_role("button", name="Refresh transfer status", exact=True).click()
        expect(page.get_by_role("button", name="Cancel transfer", exact=True)).to_be_enabled()
        cancel()
        b.actions.append("Recheck canonical access after native permission revocation")

        begin("expired ü.bin", b"expire pending staging")
        expiring = staged()["response"]["result"]["value"]
        at = fixture.rows(
            "SELECT expires_at FROM openmis_control.transfer WHERE id='"
            + expiring["id"].replace("'", "''")
            + "'"
        )[0]["expires_at"]
        expiry = fixture.maintenance(at, expire=True)
        assert expiry["expiry"]["stopped"] == 1, expiry
        page.get_by_role("button", name="Refresh transfer status", exact=True).click()
        expect(
            page.get_by_text("Staging expired; start a new transfer", exact=True)
        ).to_be_visible()
        page.get_by_role("link", name="Start a new transfer", exact=True).click()
        page.get_by_label("Select files", exact=True).set_input_files(
            [
                {
                    "name": "restarted ü.bin",
                    "mimeType": "application/octet-stream",
                    "buffer": b"new intent",
                }
            ]
        )
        page.get_by_role("button", name="Start or resume staging", exact=True).click()
        restarted = staged()["response"]["result"]["value"]
        assert restarted["id"] != expiring["id"]
        cancel()
        b.actions.append(
            "Expire a real pending transfer and create a fresh intent through the restart link"
        )
        b.capture("native-transfer-interruption.png")
        return {
            "client": b.report(),
            "before_interruption": {"transfer_id": transfer["id"], "request_key": created["key"]},
            "after_interruption": {"success_shown": False, "selected_inputs_retained": True},
            "resume": {
                "transfer_id": final["id"],
                "request_key": resumed["key"],
                "uses_reported_missing_ranges": True,
                "native_publications": len(final["published_resources"]),
                "download_sha256": sha(downloaded),
                "operation_id": publication,
            },
            "source_sha256": sha(source),
            "cancel_before_decision": {
                "published_resources": cancelled["published_resources"],
                "cancelled_shown": True,
            },
            "cancel_after_decision": {
                "cancelled_shown": False,
                "completed_shown": True,
                "operation_id": late_operation,
            },
            "revoked_access": {
                "hidden_content_disclosed": False,
                "success_shown": False,
                "status": status,
            },
            "expired_transfer": {
                "restart_action_operable": True,
                "expired_id": expiring["id"],
                "new_id": restarted["id"],
                "expiry": expiry,
            },
            "requests": b.file_requests,
        }
