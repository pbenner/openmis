"""Actual packaged WASM against real services through a controlled HTTPS transport.

Playwright forwards requests and original application responses to loopback. It
does not manufacture API results. Issued fixture sessions avoid conflating the
separate authentication-protocol acceptance suite with governance acceptance.
"""

import json
import os
import re
from contextlib import ExitStack, contextmanager
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import unquote, urlsplit
from urllib.request import HTTPRedirectHandler, Request

from fixture_transport import opener
from governance_browser_downloads import download_transport
from governance_cases import draft, selector, source_checks, update_quality_catalog
from governance_http import segment
from native_fixture import digest
from playwright.sync_api import expect, sync_playwright


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class Browser:
    def __init__(self, fixture, context, browser):
        self.fixture, self.context = fixture, context
        self.version = browser.version
        self.actions, self.requests, self.errors, self.external = [], [], [], []
        self.drop_next_write = False
        self.mutations = []
        self.hold_read_prefix = None
        self.hold_write_prefix = None
        self.held_reads = []
        self.download_transport = None
        self.http = opener(fixture.ready, NoRedirect())
        self.context.route("**/*", self.forward)
        self.session()
        self.page = context.new_page()
        self.page.set_default_timeout(120_000)
        expect.set_options(timeout=120_000)
        self.page.on("pageerror", lambda e: self.errors.append(str(e)))

    def session(self, principal="fixture_admin"):
        self.context.add_cookies(
            [
                {
                    "name": "__Host-openmis",
                    "value": self.fixture.ready["sessions"][principal + ":cookie"]["token"],
                    "url": self.fixture.ready["browser_origin"],
                    "secure": True,
                    "httpOnly": True,
                    "sameSite": "Lax",
                }
            ]
        )

    def forward(self, route):
        request = route.request
        origin = self.fixture.ready["browser_origin"]
        if not request.url.startswith(origin + "/"):
            self.external.append(request.url)
            route.abort()
            return
        path = request.url[len(origin) :]
        try:
            forwarded = Request(
                self.fixture.ready["endpoint"] + path,
                data=request.post_data_buffer,
                headers=request.all_headers(),
                method=request.method,
            )
            try:
                response = self.http.open(forwarded, timeout=120)
            except HTTPError as error:
                response = error
            with response:
                status = response.status
                headers = dict(response.headers)
                body = response.read(193 * 1024 * 1024 + 1)
                if len(body) > 193 * 1024 * 1024:
                    raise ValueError("Forwarded response exceeds fixture budget")
        except Exception as error:
            # Playwright's verbose transport exception may include request
            # headers. Keep only the error class in shareable test evidence.
            self.errors.append("Forwarded transport failed: " + type(error).__name__)
            try:
                route.abort()
            except Exception:
                pass
            return
        headers, body = self.transform_response(path, status, headers, body)
        self.requests.append({"method": request.method, "path": path, "status": status})
        self.observe_response(request, path, status, headers, body)
        if request.method in ("POST", "PATCH") and path.startswith(
            ("/api/v1/entities/", "/api/v1/relations")
        ):
            value = json.loads(body)
            self.mutations.append(
                {
                    "method": request.method,
                    "path": path,
                    "status": status,
                    "key": request.header_value("Idempotency-Key"),
                    "body": json.loads(request.post_data or "{}"),
                    "operation_id": value.get("id"),
                    "state": value.get("state"),
                }
            )
        if (
            request.method == "GET"
            and self.hold_read_prefix
            and path.startswith(self.hold_read_prefix)
        ) or (
            request.method in ("POST", "PUT", "PATCH", "DELETE")
            and self.hold_write_prefix
            and path.startswith(self.hold_write_prefix)
        ):
            self.held_reads.append((route, status, headers, body))
            return
        if self.drop_next_write and request.method in ("POST", "PUT", "PATCH", "DELETE"):
            self.drop_next_write = False
            route.abort("connectionreset")
        else:
            route.fulfill(status=status, headers=headers, body=body)

    def release_reads(self):
        self.hold_read_prefix = None
        self.hold_write_prefix = None
        for route, status, headers, body in self.held_reads:
            route.fulfill(status=status, headers=headers, body=body)
        self.held_reads.clear()

    def observe_response(self, request, path, status, headers, body):
        """Optional evidence observer; forwards the original response unchanged."""

    def transform_response(self, path, status, headers, body):
        """Original replies by default; negative protocol fixtures declare overrides."""
        return headers, body

    def goto(self, path):
        self.actions.append("Navigate " + path)
        self.page.goto(self.fixture.ready["browser_origin"] + path)

    def capture(self, name):
        self.page.screenshot(path=str(self.fixture.root / name), full_page=True)

    def report(self):
        assert not self.external and not self.errors, (self.external, self.errors)
        return {
            "kind": "browser",
            "implementation": "shared-wasm-ui",
            "version": self.version,
            "actions": self.actions,
            "requests": self.requests,
            "transport": "Real responses forwarded from loopback service under controlled HTTPS origin",
            "authentication": "Issued test session; protocol qualification is a separate suite",
            "page_errors": self.errors,
            "unexpected_external_requests": self.external,
            "fabricated_api_replies": False,
            "network_downloads": self.download_transport.report()
            if self.download_transport is not None
            else None,
        }


@contextmanager
def browser(fixture, *, browser_type=Browser, network_downloads=False):
    cache = Path(fixture.settings["browser_cache"])
    libraries = Path(fixture.settings["browser_libraries"])
    assert cache.is_absolute() and cache.is_dir() and libraries.is_absolute() and libraries.is_dir()
    os.environ["PLAYWRIGHT_BROWSERS_PATH"] = str(cache)
    environment = dict(
        os.environ,
        LD_LIBRARY_PATH=str(libraries)
        + (":" + os.environ["LD_LIBRARY_PATH"] if os.environ.get("LD_LIBRARY_PATH") else ""),
    )
    with ExitStack() as stack, sync_playwright() as playwright:
        downloads = stack.enter_context(download_transport(fixture)) if network_downloads else None
        instance = playwright.chromium.launch(
            headless=True, env=environment, args=downloads.arguments if downloads else []
        )
        context = instance.new_context(
            viewport={"width": 1440, "height": 1100}, service_workers="block", accept_downloads=True
        )
        active = browser_type(fixture, context, instance)
        active.download_transport = downloads
        try:
            yield active
        except Exception:
            try:
                active.capture("browser-failure.png")
                (fixture.root / "browser-failure.txt").write_text(
                    active.page.locator("body").inner_text()[:65_536]
                )
                (fixture.root / "browser-requests.json").write_text(
                    json.dumps(active.requests, indent=2)
                )
            except Exception:
                pass
            raise
        finally:
            active.release_reads()
            context.unroute_all(behavior="wait")
            context.close()
            instance.close()


def new_process(b, client, quality):
    page = b.page
    b.goto("/processes/new")
    page.get_by_label("Name", exact=True).fill("Browser quality workflow")
    page.get_by_label("Purpose", exact=True).fill("Measure the received specimen")
    page.get_by_label("Workspace identifier").fill(client.get("/entities/spaces")["items"][0]["id"])
    page.get_by_label("Metadata model release").select_option(quality["id"])
    page.get_by_role("button", name="Pin selected release").click()
    page.get_by_role("button", name="Add workflow node").click()
    page.get_by_label("Node title").fill("Measure specimen")
    page.get_by_label("Type search").fill("QUALITY_SPECIMEN")
    page.get_by_label("Metadata type", exact=True).select_option(index=1)
    page.get_by_role("button", name="Add output").click()
    expect(page.get_by_label("Require QUALITY_SCORE")).to_be_checked()
    expect(page.get_by_label("Require QUALITY_SCORE")).to_be_disabled()
    page.get_by_label("Require QUALITY_STAGE").check()
    b.actions.append(
        "Compose a node with a pinned type and additional required property; source-required score remains enforced"
    )


def composition(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    bam = releases["org.bamresearch.bam-masterdata"]
    checks = source_checks(fixture)
    with browser(fixture) as b:
        page = b.page
        b.goto("/schemata/" + segment(bam["id"]))
        expect(
            page.get_by_role("heading", name=bam["bundle"]["package"]["name"], exact=True)
        ).to_be_visible()
        expect(page.get_by_text(bam["content_digest"], exact=True)).to_be_visible()
        expect(page.get_by_text(bam["authority_ids"][0], exact=True)).to_be_visible()
        source_link = page.get_by_role("link", name=bam["source_repository"], exact=False)
        expect(source_link).to_be_visible()
        assert source_link.get_attribute("href") == bam["source_repository"]
        b.actions.append(
            "Inspect the packaged BAM definitions, source identity and maintainer authority"
        )
        new_process(b, client, quality)
        expect(page.get_by_role("heading", name="Process definition", exact=True)).to_be_visible()
        expect(page.locator(".eyebrow").filter(has_text="DATA MODEL")).to_be_visible()
        expect(page.get_by_label("Metadata model release")).to_be_visible()
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        identity = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
        page.get_by_role("button", name="Publish process", exact=True).click()
        expect(page.get_by_text("Process published.", exact=True)).to_be_visible()
        published = client.get("/processes/" + segment(identity))
        node = published["steps"][0]
        expected = {
            "inputs": [],
            "outputs": [
                {
                    "schema_release_id": quality["id"],
                    "kind": "objects",
                    "type_code": "QUALITY_SPECIMEN",
                }
            ],
            "required_properties": [
                {
                    "type": {
                        "schema_release_id": quality["id"],
                        "kind": "objects",
                        "type_code": "QUALITY_SPECIMEN",
                    },
                    "property_code": "QUALITY_STAGE",
                }
            ],
        }
        stored = {k: node[k] for k in expected}
        assert stored == expected
        expect(page.get_by_label("Require QUALITY_STAGE")).to_be_checked()
        expect(page.get_by_label("Require QUALITY_SCORE")).to_be_disabled()
        b.capture("published-process-bindings.png")
        page.get_by_label("Purpose", exact=True).fill("Revised local workflow purpose")
        page.get_by_role("button", name="Save draft", exact=True).click()
        expect(page.get_by_text("Draft saved.", exact=True)).to_be_visible()
        assert source_checks(fixture) == checks
        before = client.get(
            "/processes/" + segment(identity) + "/revisions/" + segment(published["revision"])
        )
        update_quality_catalog(fixture, client, quality)
        b.session()
        b.goto("/processes/" + segment(identity))
        expect(page.get_by_role("region", name="Pinned metadata models")).to_contain_text("1.0.0")
        expect(page.get_by_label("Metadata model release")).to_contain_text("1.0.1")
        after = client.get(
            "/processes/" + segment(identity) + "/revisions/" + segment(published["revision"])
        )
        assert after == before
        page.get_by_label("Revision to inspect").fill(published["revision"])
        page.get_by_role("button", name="Inspect revision", exact=True).click()
        expect(page.get_by_text("Historical revision — read only", exact=True)).to_be_visible()
        b.actions.append(
            "Publish explicit bindings, edit the local workflow and inspect immutable history after a catalog update"
        )
        return {
            "client": b.report(),
            "preparation_steps_required": [],
            "displayed_terms": {
                "composition": "Data model",
                "reusable_definitions": "Metadata model",
                "workflow_definition": "Process definition",
            },
            "catalog": {
                "source_visible": True,
                "revision_visible": True,
                "authority_visible": True,
            },
            "published": {
                "nodes": [
                    {
                        "visible_bindings": expected,
                        "stored_bindings": stored,
                        "constraints_weakened": False,
                    }
                ]
            },
            "workflow_only_edit": {"source_review_required": source_checks(fixture) != checks},
            "catalog_upgrade": {"before_binding": before["steps"], "after_binding": after["steps"]},
        }


def proposal(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    saved = "Metadata proposal saved. Its definitions remain inactive."
    failures = {}
    with browser(fixture) as b:
        page = b.page
        b.goto("/schema-proposals/new")
        page.get_by_label("Title", exact=True).fill("Browser controlled extension")
        page.get_by_label("Rationale", exact=True).fill("Record additional specimen context")
        page.get_by_label("Base metadata model", exact=True).select_option(quality["id"])
        page.get_by_role("button", name="Use this baseline").click()
        page.get_by_label("New definition code").fill("GOVERNANCE_CONTEXT")
        page.get_by_label("New definition label").fill("Governance context")
        page.get_by_label("Search Declaring type", exact=True).fill("QUALITY_SPECIMEN")
        page.get_by_label("Declaring type", exact=True).select_option(index=1)
        page.get_by_role("button", name="Add to candidate", exact=True).click()
        expect(
            page.get_by_text("GOVERNANCE_CONTEXT added to this inactive candidate.", exact=False)
        ).to_be_visible()

        def inputs():
            return {
                k: page.get_by_label(k, exact=True).input_value() for k in ("Title", "Rationale")
            }

        def retained(name, before, message, success=saved):
            after = inputs()
            assert before == after and message
            expect(page.get_by_text(success, exact=True)).to_have_count(0)
            failures[name] = {
                "authorized_inputs_before": before,
                "authorized_inputs_after": after,
                "success_shown": False,
                "message": message,
            }

        page.get_by_label("Title", exact=True).fill("")
        before = inputs()
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("alert")).to_be_visible()
        retained("validation", before, page.get_by_role("alert").inner_text())
        page.get_by_label("Title", exact=True).fill("Browser controlled extension")
        b.drop_next_write = True
        before = inputs()
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("button", name="Retry the same request")).to_be_visible()
        retained(
            "network",
            before,
            "Transport response lost after server processing; exact request can be retried",
        )
        page.get_by_role("button", name="Retry the same request").click()
        expect(page.get_by_text(saved, exact=True)).to_be_visible()
        identity = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
        path = "/schema-proposals/" + segment(identity)
        p = client.get(path)
        assert p["state"] == "draft"
        assert any(
            d["ref"]["code"] == "GOVERNANCE_CONTEXT"
            for d in p["candidate_bundle"]["definitions"]["propertyDefinitions"]
        )
        b.actions.append(
            "Create an inactive extension, retain validation/network edits and retry the exact durable request"
        )
        with page.expect_download() as downloaded:
            page.get_by_role("button", name="Download review package").click()
        download = downloaded.value
        destination = fixture.root / "browser-review-package.json"
        download.save_as(destination)
        package = json.loads(destination.read_text())
        assert package["contribution_artifact"] == p["candidate_bundle"]
        assert package["proposal"]["candidate_digest"] == p["candidate_digest"]
        assert (
            page.get_by_role(
                "button", name=re.compile("approve locally|local approval|override approval", re.I)
            ).count()
            == 0
        )
        pending_digest = p["candidate_digest"]
        body = draft(p)
        body["rationale"] = "Concurrent authorized editor revision"
        newer = client.submit("PATCH", path, body, p["revision"])
        page.get_by_label("Rationale", exact=True).fill("Retain my conflicting edit")
        before = inputs()
        page.get_by_role("button", name="Save metadata proposal", exact=True).click()
        expect(page.get_by_role("alert")).to_be_visible()
        retained("conflict", before, page.get_by_role("alert").inner_text())
        b.goto("/schema-proposals/" + segment(identity))
        expect(page.get_by_label("Rationale", exact=True)).to_have_value(newer["rationale"])
        uris = fixture.source(newer, entries, available=False)
        page.get_by_label("Source review links (one per line)").fill("\n".join(uris))
        before = inputs()
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(
            page.locator(".review-evidence article p").filter(has_text="Verification unavailable")
        ).to_be_visible()
        retained(
            "review_unavailable",
            before,
            "Source evidence unavailable; approval is not established",
            success="Source-approved",
        )
        pending = client.get(path)
        assert pending["state"] != "approved"
        before_history = client.get(path + "?revision=" + segment(p["revision"]))
        fixture.source(pending, entries)
        page.get_by_role("button", name="Check source review", exact=True).click()
        expect(page.get_by_text("Source-approved", exact=True)).to_be_visible()
        approved = client.get(path)
        authority = approved["authority_ids"][0]
        expect(page.get_by_text(authority, exact=True).first).to_be_visible()
        assert any(
            e["authority_id"] == authority and e["verification_state"] == "verified"
            for e in approved["review_evidence"]
        )
        b.capture("proposal-source-approved.png")
        page.get_by_label("Audit revision to inspect").fill(p["revision"])
        page.get_by_role("button", name="Inspect proposal revision", exact=True).click()
        expect(
            page.get_by_text("Historical audit revision — read only", exact=True)
        ).to_be_visible()
        after_history = client.get(path + "?revision=" + segment(p["revision"]))
        assert before_history == after_history
        new_process(b, client, quality)
        page.get_by_label("Type search").fill("")
        expect(page.get_by_label("Require GOVERNANCE_CONTEXT")).to_have_count(0)
        assert not client.get("/models")["items"]
        # Inspect a real approved-source preview. Activation remains queued until
        # the isolated native participant worker consumes the durable operation.
        preview = client.preview(selector(approved), client.get("/capabilities")["model_revision"])
        assert preview["can_apply"], preview["blockers"]
        b.goto("/model-previews/" + segment(preview["id"]))
        page.get_by_role("button", name="Activate this metadata model", exact=True).click()
        expect(page.get_by_role("button", name="Refresh activation status")).to_be_visible()
        success = "Metadata activation completed and its application history was recorded."
        expect(page.get_by_text(success, exact=True)).to_have_count(0)
        b.capture("activation-still-pending.png")
        jobs = fixture.rows(
            "SELECT id,state FROM openmis_control.job WHERE kind='apply_model_preview'"
        )
        assert len(jobs) == 1 and jobs[0]["state"] == "queued"
        dispatch = fixture.dispatch(jobs[0]["id"])
        assert dispatch["dispatch_status"] == "completed"
        # The real editor polls automatically; completion can remove the refresh
        # button before a click is delivered. Observe its terminal receipt.
        expect(page.get_by_text(success, exact=True)).to_be_visible()
        assert any(
            r["method"] == "GET"
            and r["path"] == "/api/v1/operations/" + jobs[0]["id"]
            and r["status"] == 200
            for r in b.requests
        )
        b.actions.append(
            "Verify source approval and historical evidence, then distinguish a queued activation from its completed receipt"
        )
        return {
            "client": b.report(),
            "proposal": {"active": False, "candidate_digest": pending_digest},
            "proposal_observation_phase": "Before activation; the later pending-operation test completes a separate activation",
            "pending_definition_selectable_for_data_entry": False,
            "local_approval_control_present": False,
            "download": {
                "candidate_digest": package["proposal"]["candidate_digest"],
                "sha256": digest(destination),
            },
            "external_submission_sent": False,
            "failures": failures,
            "pending_operation": {"success_shown": False},
            "approved": {"authority_displayed": authority, "verified_authority": authority},
            "previous_revision": {"before": before_history, "after": after_history},
        }
