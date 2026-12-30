"""Browser contract fixtures for the real shared WASM UI, without native-write claims."""

import json
import os
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import pytest
from playwright.sync_api import expect, sync_playwright

pytestmark = pytest.mark.integration


def problem(status, code):
    return {
        "type": "about:blank",
        "title": "Request failed",
        "status": status,
        "detail": "The requested action is unavailable.",
        "code": code,
        "trace_id": "browser-fixture",
        "field_errors": [],
    }


class State:
    def __init__(self, bundle, prefix, oidc=False):
        self.bundle = bundle
        self.prefix = prefix
        self.oidc = oidc
        self.authenticated = False
        self.api_version = "1"
        self.status = "prepared"
        self.revision = "1"
        self.cancel_requests = []
        self.complete_requests = 0
        self.drop_cancel = False
        self.delay = None
        self.active_reads = 0
        self.peak_reads = 0
        self.lock = threading.Lock()
        self.origin = ""
        self.management = None
        self.catalog = None
        self.processes = None
        self.proposals = None
        self.models = None
        self.record_forms = None

    def operation(self):
        value = {
            "id": "operation-one",
            "revision": self.revision,
            "operation_id": "update_entity",
            "state": self.status,
            "accepted_at": "2026-12-28T10:00:00Z",
            "updated_at": "2026-12-28T10:00:01Z",
            "cancellable": self.status == "prepared",
        }
        if self.status == "failed":
            value["error"] = problem(409, "fixture_rejected")
        if self.status == "completed":
            value.update(
                result_pruned=True, result_identity={"kind": "entity", "id": "retained-record"}
            )
        return value

    def session(self):
        return {
            "id": "browser-session",
            "identity": {
                "id": "actor",
                "revision": "1",
                "user_name": "researcher",
                "display_name": "Researcher",
                "active": True,
            },
            "expires_at": "2026-12-29T00:00:00Z",
            "mode": "cookie",
        }


@contextmanager
def application(bundle, prefix="/first/api/v1/", oidc=False):
    state = State(bundle, prefix, oidc)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def reply(self, status, value=None, headers=None, raw=None):
            data = raw if raw is not None else json.dumps(value).encode()
            self.send_response(status)
            self.send_header(
                "Content-Type", (headers or {}).get("Content-Type", "application/json")
            )
            self.send_header("Cache-Control", "no-store")
            self.send_header("Referrer-Policy", "no-referrer")
            self.send_header(
                "Content-Security-Policy",
                "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'",
            )
            for key, value in (headers or {}).items():
                if key != "Content-Type":
                    self.send_header(key, value)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def authorized(self):
            return state.authenticated and "__Host-openmis=fixture-session" in self.headers.get(
                "Cookie", ""
            )

        def login(self):
            state.authenticated = True
            self.reply(
                200,
                state.session(),
                {
                    "Set-Cookie": "__Host-openmis=fixture-session; Secure; HttpOnly; SameSite=Lax; Path=/",
                    "X-CSRF-Token": "fixture-csrf",
                },
            )

        def do_GET(self):
            parsed = urlsplit(self.path)
            path = parsed.path
            if path == "/ui-bootstrap.json":
                return self.reply(
                    200,
                    {
                        "api_base": state.prefix,
                        "login_redirect_path": "/login/callback",
                        "allow_loopback_http": True,
                    },
                )
            if path == "/provider/authorize":
                query = parse_qs(parsed.query)
                self.send_response(302)
                self.send_header(
                    "Location", f"/login/callback?state={query['state'][0]}&code=fixture-code"
                )
                self.end_headers()
                return
            if path.startswith(state.prefix):
                route = path.removeprefix(state.prefix)
                if route == "auth/providers":
                    return self.reply(
                        200,
                        {
                            "items": [
                                {
                                    "id": "institution",
                                    "label": "Institution",
                                    "modes": ["browser_redirect" if state.oidc else "credentials"],
                                }
                            ]
                        },
                    )
                if not self.authorized():
                    return self.reply(401, problem(401, "authentication_required"))
                if route == "auth/session":
                    return self.reply(200, state.session(), {"X-CSRF-Token": "fixture-csrf"})
                if route == "capabilities":
                    return self.reply(
                        200,
                        {
                            "api_version": state.api_version,
                            "server_version": "fixture",
                            "installation_id": "browser-fixture",
                            "active_family": state.models.active_family
                            if state.models
                            else ("openbis" if state.management else "openmis"),
                            "write_mode": (
                                state.record_forms.write_mode
                                if state.record_forms
                                else (state.models.write_mode if state.models else "read_only")
                            ),
                            "epoch": "1",
                            "entity_kinds": [],
                            "property_kinds": [],
                            "operations": ["list_operations", "get_operation", "cancel_operation"]
                            + (state.management.operations if state.management else [])
                            + (state.catalog.operations if state.catalog else [])
                            + (state.processes.operations if state.processes else [])
                            + (state.proposals.operations if state.proposals else [])
                            + (state.models.operations if state.models else [])
                            + (state.record_forms.operations if state.record_forms else []),
                            "compatibility_profiles": state.management.profiles
                            if state.management
                            else [],
                            "features": state.record_forms.features if state.record_forms else [],
                            "search_index_state": "unavailable",
                            "model_revision": state.models.native_revision if state.models else "1",
                            "max_page_size": 200,
                            "transfer_chunk_bytes": 8388608,
                        },
                    )
                if state.record_forms and state.record_forms.get(self, route):
                    return
                if state.management and state.management.get(self, route):
                    return
                if state.catalog and state.catalog.get(self, route):
                    return
                if state.models and state.models.get(self, route):
                    return
                if state.proposals and state.proposals.get(self, route):
                    return
                if state.processes and state.processes.get(self, route):
                    return
                if route == "operations":
                    return self.reply(
                        200,
                        {
                            "items": [state.operation()],
                            "page": {"has_more": False, "next_cursor": None},
                        },
                    )
                if route == "operations/operation-one":
                    value = state.operation()
                    with state.lock:
                        state.active_reads += 1
                        state.peak_reads = max(state.peak_reads, state.active_reads)
                    try:
                        if state.delay is not None:
                            started, release = state.delay
                            started.set()
                            release.wait(10)
                        return self.reply(200, value)
                    finally:
                        with state.lock:
                            state.active_reads -= 1
                return self.reply(404, problem(404, "not_found"))
            names = {
                "/assets/app.js": ("app.js", "text/javascript"),
                "/assets/openmis_ui.js": ("openmis_ui.js", "text/javascript"),
                "/assets/openmis_ui_bg.wasm": ("openmis_ui_bg.wasm", "application/wasm"),
                "/assets/style.css": ("style.css", "text/css"),
            }
            if path in names:
                name, mime = names[path]
            elif path in [
                "/",
                "/login",
                "/login/callback",
                "/operations",
                "/compatibility",
                "/schemata",
                "/workspace",
                "/records",
                "/transfers",
                "/processes",
                "/processes/new",
                "/schema-proposals",
                "/schema-proposals/new",
                "/models",
                "/model-applications",
                "/model-previews/new",
            ] or path.startswith(
                (
                    "/records/",
                    "/transfers/",
                    "/operations/",
                    "/handovers/",
                    "/schemata/",
                    "/processes/",
                    "/schema-proposals/",
                    "/models/",
                    "/model-previews/",
                )
            ):
                name, mime = "index.html", "text/html"
            else:
                return self.reply(404, problem(404, "not_found"))
            return self.reply(
                200, headers={"Content-Type": mime}, raw=(state.bundle / name).read_bytes()
            )

        def do_POST(self):
            body = json.loads(
                self.rfile.read(int(self.headers.get("Content-Length", "0"))) or b"{}"
            )
            route = urlsplit(self.path).path.removeprefix(state.prefix)
            if route == "auth/sessions":
                if state.oidc:
                    return self.reply(
                        200,
                        {
                            "challenge_id": "fixture-challenge",
                            "provider_id": "institution",
                            "mode": "browser_redirect",
                            "authorization_url": f"{state.origin}/provider/authorize?state=fixture-state",
                            "expires_at": "2026-12-29T00:00:00Z",
                        },
                    )
                if (
                    body.get("user_name") != "researcher"
                    or body.get("password") != "fixture-password"
                ):
                    return self.reply(401, problem(401, "authentication_required"))
                return self.login()
            if route == "auth/sessions/complete":
                state.complete_requests += 1
                if (
                    body.get("challenge_id") != "fixture-challenge"
                    or body.get("provider_response", {}).get("state") != "fixture-state"
                ):
                    return self.reply(401, problem(401, "authentication_required"))
                return self.login()
            if not self.authorized():
                return self.reply(401, problem(401, "authentication_required"))
            if (
                self.headers.get("X-CSRF-Token") != "fixture-csrf"
                or self.headers.get("Origin") != state.origin
            ):
                return self.reply(403, problem(403, "csrf_rejected"))
            if state.record_forms and state.record_forms.write(self, route, body):
                return
            if state.management and state.management.write(self, route, body):
                return
            if state.models and state.models.write(self, route, body):
                return
            if state.proposals and state.proposals.write(self, route, body):
                return
            if state.processes and state.processes.write(self, route, body):
                return
            if route == "operations/operation-one/cancel":
                state.cancel_requests.append(
                    (self.headers.get("Idempotency-Key"), self.headers.get("If-Match"))
                )
                state.status = "aborting"
                state.revision = "2"
                if state.drop_cancel:
                    self.close_connection = True
                    return
                return self.reply(
                    202,
                    {
                        "id": "cancel-receipt",
                        "revision": "2",
                        "operation_id": "cancel_operation",
                        "state": "completed",
                        "accepted_at": "2026-12-28T10:00:00Z",
                        "updated_at": "2026-12-28T10:00:01Z",
                        "cancellable": False,
                        "result": {
                            "kind": "operation_status",
                            "value": {"operation_id": "operation-one", "state": "prepared"},
                        },
                    },
                    {"Location": f"{state.prefix}operations/cancel-receipt"},
                )
            return self.reply(404, problem(404, "not_found"))

        def do_PUT(self):
            if not self.authorized():
                return self.reply(401, problem(401, "authentication_required"))
            if (
                self.headers.get("X-CSRF-Token") != "fixture-csrf"
                or self.headers.get("Origin") != state.origin
            ):
                return self.reply(403, problem(403, "csrf_rejected"))
            size = int(self.headers.get("Content-Length", "0"))
            assert 0 < size <= 8388608
            body = self.rfile.read(size)
            route = urlsplit(self.path).path.removeprefix(state.prefix)
            if (
                state.record_forms
                and hasattr(state.record_forms, "put")
                and state.record_forms.put(self, route, body)
            ):
                return
            return self.reply(404, problem(404, "not_found"))

        def do_PATCH(self):
            self.do_POST()

        def do_DELETE(self):
            if not self.authorized() or self.headers.get("X-CSRF-Token") != "fixture-csrf":
                return self.reply(403, problem(403, "csrf_rejected"))
            route = urlsplit(self.path).path.removeprefix(state.prefix)
            if (
                route.startswith(("entities/", "entity-files/", "snapshots/", "transfers/"))
                and state.record_forms
            ):
                assert int(self.headers.get("Content-Length", "0")) == 0
                if state.record_forms.write(self, route, None):
                    return
            state.authenticated = False
            return self.reply(
                204,
                raw=b"",
                headers={
                    "Set-Cookie": "__Host-openmis=; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"
                },
            )

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    state.origin = f"http://127.0.0.1:{server.server_port}"
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield state
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


@pytest.fixture
def bundle():
    path = Path(os.environ["OPENMIS_UI_BUNDLE"])
    assert path.is_absolute() and (path / "openmis_ui_bg.wasm").is_file()
    return path


@pytest.fixture
def page():
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch()
        page = browser.new_page(viewport={"width": 1440, "height": 1000})
        page.set_default_timeout(15_000)
        yield page
        browser.close()


def screenshot(page, name):
    root = Path(os.environ["OPENMIS_UI_EVIDENCE_ROOT"])
    assert root.is_absolute()
    root.mkdir(parents=True, exist_ok=True)
    page.screenshot(path=str(root / name), full_page=True)


def sign_in(page, state):
    page.goto(state.origin + "/login")
    expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
    page.get_by_role("button", name="Continue with Institution").click()
    if not state.oidc:
        page.get_by_label("User name", exact=True).fill("researcher")
        page.get_by_label("Password", exact=True).fill("fixture-password")
        page.get_by_role("button", name="Sign in", exact=True).click()
    expect(page.get_by_role("heading", name="Research starts here.")).to_be_visible()


def test_login_status_cancellation_pruning_expiry_keyboard_and_zoom(bundle, page):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    with application(bundle) as state:
        page.goto(state.origin + "/login")
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        page.keyboard.press("Tab")
        expect(page.get_by_role("link", name="Skip to content")).to_be_focused()
        screenshot(page, "login.png")
        sign_in(page, state)
        screenshot(page, "overview.png")
        page.get_by_role("link", name="View operations").click()
        page.get_by_role("link", name="update entity", exact=True).click()
        expect(page.get_by_text("Prepared", exact=True)).to_be_visible()
        page.get_by_role("button", name="Cancel pending work").click()
        expect(page.get_by_text("Cleaning up", exact=True)).to_be_visible()
        expect(page.get_by_role("button", name="Cancel pending work")).to_be_disabled()
        assert len(state.cancel_requests) == 1
        assert len(state.cancel_requests[0][0]) >= 16
        assert state.cancel_requests[0][1] == '"1"'
        state.status = "cancelled"
        page.get_by_role("button", name="Refresh status").click()
        expect(page.get_by_text("Cancelled", exact=True)).to_be_visible()
        expect(
            page.get_by_text(
                "Cancellation was requested. This operation remains pending until cleanup is verified.",
                exact=True,
            )
        ).to_have_count(0)
        screenshot(page, "operation-cancelled.png")
        state.status = "completed"
        page.reload()
        expect(
            page.get_by_role("heading", name="Result details are no longer retained")
        ).to_be_visible()
        expect(page.get_by_text("retained-record", exact=True)).to_be_visible()
        page.evaluate("document.documentElement.style.zoom = '2'")
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth + 2")
        screenshot(page, "operation-zoom.png")
        state.authenticated = False
        page.get_by_role("button", name="Refresh status").click()
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        expect(page.get_by_text("retained-record", exact=True)).to_have_count(0)
    assert not errors


def test_endpoint_change_oidc_callback_and_incompatible_server(bundle, page):
    with application(bundle, prefix="/second/api/v1/", oidc=True) as state:
        sign_in(page, state)
        assert state.complete_requests == 1
        assert "code=" not in page.url and "state=" not in page.url
        page.get_by_role("button", name="Sign out", exact=True).click()
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        state.api_version = "2"
        page.evaluate(
            "sessionStorage.setItem('openmis.pending_login', JSON.stringify({challenge_id: 'fixture-challenge', state: 'expected-state'}))"
        )
        page.goto(state.origin + "/login/callback?state=incorrect-state&code=invalid-code")
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        assert state.complete_requests == 1
        assert "code=" not in page.url
        page.get_by_role("button", name="Continue with Institution").click()
        expect(
            page.get_by_text("This server needs a different version of the OpenMIS client.")
        ).to_be_visible()
        expect(page.get_by_role("button", name="Cancel pending work")).to_have_count(0)


def test_lost_cancel_response_and_late_receipt_after_logout_do_not_repeat_or_reveal_work(
    bundle, page
):
    with application(bundle) as state:
        sign_in(page, state)
        page.goto(state.origin + "/operations/operation-one")
        expect(page.get_by_text("Prepared", exact=True)).to_be_visible()
        state.drop_cancel = True
        page.get_by_role("button", name="Cancel pending work").click()
        expect(page.get_by_text("Cleaning up", exact=True)).to_be_visible()
        assert len(state.cancel_requests) == 1
        started, release = threading.Event(), threading.Event()
        state.delay = started, release
        page.get_by_role("button", name="Refresh status").click()
        assert started.wait(5)
        page.get_by_role("button", name="Sign out", exact=True).click()
        expect(page.get_by_role("heading", name="Sign in to your workspace")).to_be_visible()
        release.set()
        state.delay = None
        expect(page.get_by_role("heading", name="Operation status")).to_have_count(0)
        assert len(state.cancel_requests) == 1


def test_status_refresh_bursts_are_bounded_by_the_transport(bundle, page):
    with application(bundle) as state:
        sign_in(page, state)
        page.goto(state.origin + "/operations/operation-one")
        expect(page.get_by_text("Prepared", exact=True)).to_be_visible()
        started, release = threading.Event(), threading.Event()
        state.delay = started, release
        page.get_by_role("button", name="Refresh status").evaluate(
            "async button => { for (let i=0;i<24;i++) { button.click(); "
            "await new Promise(resolve => setTimeout(resolve, 10)); } }"
        )
        assert started.wait(5)
        expect(
            page.get_by_text("Other requests are still running. Wait a moment, then try again.")
        ).to_be_visible()
        assert state.peak_reads <= 8
        release.set()
        state.delay = None
