"""Compose actual browser/native clients for the same workflow definitions."""

import hashlib
import json
import socket
import subprocess
import uuid
from contextlib import contextmanager
from pathlib import Path
from types import SimpleNamespace

from desktop_secret_fixture import private_session
from fixture_transport import opener
from governance_browser import Browser, NoRedirect
from playwright.sync_api import sync_playwright
from ui_display import activate_environment, display, expand
from ui_environment import browser_version, package, verify_driver, verify_runtime
from ui_exports import browser_export, native_export
from ui_page import BrowserTransport, NativeTransport, Page
from ui_protocol_fault import unsupported_version
from ui_proxy import relay
from ui_runtime import application_runtime, verify_application_runtime
from ui_webdriver import native_driver


class GraphicalBrowser(Browser):
    def __init__(self, *args, **kwargs):
        self.protocol_version_fault = False
        self.protocol_faults = []
        super().__init__(*args, **kwargs)

    def transform_response(self, path, status, headers, body):
        if self.protocol_version_fault and path == "/api/v1/capabilities" and status == 200:
            return unsupported_version(path, status, headers, body, self.protocol_faults)
        return headers, body

    def observe_response(self, request, path, status, headers, body):
        if request.method in {"POST", "PATCH", "DELETE"} and path.startswith(
            ("/api/v1/entities/", "/api/v1/relations")
        ):
            self.requests[-1].update(
                request_sha256=hashlib.sha256(request.post_data_buffer or b"").hexdigest(),
                idempotency_key=request.header_value("Idempotency-Key"),
                precondition=request.header_value("If-Match"),
            )


@contextmanager
def browser_client(settings, manifest, selected, fixture):
    # The executor sets the explicit Playwright cache and dependency search path
    # at its process boundary, before starting this transport.
    with sync_playwright() as playwright:
        browser = getattr(playwright, selected["browser"]).launch(headless=True)
        context = browser.new_context(
            viewport={"width": 1440, "height": 1100}, service_workers="block", accept_downloads=True
        )
        try:
            browser_version(manifest, selected["browser"], browser.version)
            connected = GraphicalBrowser(fixture, context, browser)
            page = Page(BrowserTransport(connected.page), fixture.ready["browser_origin"])
            connected.actions = page.actions

            def rebind():
                # A fixture service restart creates a new owned Unix socket as
                # well as fresh sessions. Forward to that actual service.
                connected.http = opener(fixture.ready, NoRedirect())
                connected.session()

            def new_session(_name, principal="fixture_admin"):
                connected.http = opener(fixture.ready, NoRedirect())
                connected.session(principal)
                page.goto("/")

            yield SimpleNamespace(
                page=page,
                requests=connected.requests,
                errors=connected.errors,
                external=connected.external,
                runtime={"browser": browser.version},
                engine=selected["browser"],
                package=None,
                relay=connected,
                rebind=rebind,
                new_session=new_session,
                protocol_faults=connected.protocol_faults,
                export=lambda selector, filename: browser_export(
                    page, fixture.root, selector, filename
                ),
            )
        finally:
            context.unroute_all(behavior="wait")
            context.close()
            browser.close()


def seed_session(secret_tool, env, preferences, profile, token):
    account = json.dumps(
        [preferences["instance_id"], profile["id"], profile["api_base"]],
        separators=(",", ":"),
        ensure_ascii=False,
    )
    result = subprocess.run(
        [
            secret_tool,
            "store",
            "--label=OpenMIS isolated acceptance session",
            "service",
            "org.openmis.desktop.session",
            "username",
            account,
        ],
        input=token,
        text=True,
        env=env,
        capture_output=True,
        timeout=30,
    )
    if result.returncode:
        raise RuntimeError("Could not seed the private native credential collection")


@contextmanager
def desktop_client(settings, manifest, selected, fixture):
    native = settings["native"]
    root = Path(native.get("client_root", str(fixture.root / "native-client")))
    if not root.is_absolute() or root.is_symlink():
        raise ValueError("An absolute owned native client directory is required")
    root.mkdir(mode=0o700)
    launcher, receipt = package(
        Path(native["package_manifest"]), Path(settings["ui"]), selected["format"], root
    )
    driver = Path(native["webdriver"])
    driver_receipt = verify_driver(
        Path(native["webdriver_archive"]),
        driver,
        manifest["runtimes"][selected.get("application_runtime", selected["runtime"])][
            "webdriver_package"
        ],
        root,
    )
    session_parent = Path(native.get("session_parent", str(root)))
    if not session_parent.is_absolute() or session_parent.is_symlink():
        raise ValueError("An absolute owned native session directory is required")
    session_parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    session_root = session_parent / ("session-" + uuid.uuid4().hex[:12])
    # Filesystem Unix sockets have a kernel path-length limit. Keep the fixture
    # location explicit so long evidence paths do not change resource ownership.
    if len(bytes(session_root / "control" / "socket")) >= 104:
        raise ValueError("Configure a shorter native session_parent for Unix sockets")
    (root / "session-location.json").write_text(json.dumps({"root": str(session_root)}))
    args = SimpleNamespace(
        root=session_root,
        daemon=Path(native["keyring_daemon"]),
        library_path=native["library_path"],
        nss_wrapper=Path(native["nss_wrapper"]) if native.get("nss_wrapper") else None,
        dbus_daemon=native["dbus_daemon"],
        gdbus=native["gdbus"],
        gsettings_schema_dir=native.get("environment", {}).get("GSETTINGS_SCHEMA_DIR"),
    )
    with private_session(args) as (_session_root, env), relay(fixture.ready) as proxy:
        if "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS" in native.get("environment", {}):
            raise ValueError("Client acceptance must retain the WebKit process sandbox")
        env.update(native.get("environment", {}))
        downloads = root / "downloads"
        downloads.mkdir(mode=0o700)
        download_path = str(downloads)
        if any(c in download_path for c in "\n\r$"):
            raise ValueError(
                "This fixture download directory cannot be expressed as an XDG user directory"
            )
        escaped = download_path.replace("\\", "\\\\").replace('"', '\\"')
        (Path(env["XDG_CONFIG_HOME"]) / "user-dirs.dirs").write_text(
            'XDG_DOWNLOAD_DIR="' + escaped + '"\n'
        )
        env["TAURI_WEBVIEW_AUTOMATION"] = "true"
        with display(native["display"], selected["display"], root, env) as env:
            activate_environment(native["gdbus"], env)
            prefix = expand(
                native.get("command_prefix", []),
                {
                    "root": fixture.root,
                    "runtime": env["XDG_RUNTIME_DIR"],
                    "session": session_root,
                    "application": root / "application",
                },
            )
            measured = json.loads(
                subprocess.check_output(
                    [
                        *expand(
                            native.get("probe_prefix", native.get("command_prefix", [])),
                            {
                                "root": fixture.root,
                                "runtime": env["XDG_RUNTIME_DIR"],
                                "session": session_root,
                                "application": root / "application",
                            },
                        ),
                        native.get("probe_python", settings["python"]),
                        str(Path(__file__).with_name("ui_environment.py")),
                        "--probe",
                    ],
                    env=env,
                    text=True,
                    cwd=root,
                    timeout=30,
                )
            )
            verify_runtime(manifest, selected, measured)
            measured["webdriver"] = driver_receipt
            profile = {
                "id": "fixture",
                "label": "Acceptance workspace",
                "api_base": proxy.endpoint + "/api/v1/",
                "allow_loopback_http": True,
            }
            preferences = {
                "instance_id": str(uuid.uuid4()),
                "profiles": [profile],
                "selected": profile["id"],
            }
            preferences_root = root / "preferences"
            preferences_root.mkdir(mode=0o700)
            preferences_path = preferences_root / "profiles.json"
            preferences_path.write_text(json.dumps(preferences))
            preferences_path.chmod(0o600)

            def rebind():
                proxy.ready = fixture.ready
                seed_session(
                    native["secret_tool"],
                    env,
                    preferences,
                    profile,
                    fixture.ready["sessions"]["fixture_admin:bearer"]["token"],
                )

            if native.get("seed_initial_session", True):
                rebind()
            with socket.socket() as reservation:
                reservation.bind(("127.0.0.1", 0))
                port = reservation.getsockname()[1]
            command = [*prefix, str(driver), "--host=127.0.0.1", "--port=" + str(port)]
            driver_env = dict(env)
            if native.get("webdriver_library_path"):
                driver_env["LD_LIBRARY_PATH"] = (
                    expand(
                        [native["webdriver_library_path"]], {"application": root / "application"}
                    )[0]
                    + ":"
                    + env.get("LD_LIBRARY_PATH", "")
                )
            arguments = [
                "--preferences-dir",
                str(preferences_root),
                "--cache-dir",
                str(root / "application-cache"),
            ]
            with native_driver(
                command,
                driver_env,
                root,
                root / "driver.log",
                "http://127.0.0.1:" + str(port),
                launcher,
                arguments,
            ) as connection:
                if connection.capabilities.get("browserVersion") != manifest["native_tools"]["wry"]:
                    raise ValueError("Packaged webview does not match the pinned Wry version")
                measured["application"] = application_runtime(
                    connection.process_id,
                    root / "application/usr/bin/openmis-desktop",
                    native.get("probe_python", settings["python"]),
                    env,
                    root,
                    probe_prefix=expand(
                        native.get("runtime_probe_prefix", []),
                        {
                            "root": fixture.root,
                            "runtime": env["XDG_RUNTIME_DIR"],
                            "session": session_root,
                            "application": root / "application",
                        },
                    ),
                )
                verify_application_runtime(manifest, selected, measured["application"])
                page = Page(NativeTransport(connection), "tauri://localhost")

                def new_session(name, principal="fixture_admin"):
                    # Keep revoked-profile markers intact. A fresh profile is
                    # created through the real UI, then receives an issued test
                    # session in the private OS credential collection.
                    proxy.ready = fixture.ready
                    page.goto("/profiles")
                    page.fill({"label": "Workspace name"}, name)
                    page.fill({"label": "Server API address"}, profile["api_base"])
                    page.click({"label": "Allow HTTP for a server on this computer"})
                    page.click({"role": "button", "name": "Save workspace"})

                    def saved():
                        current = json.loads(preferences_path.read_text())
                        matches = [p for p in current["profiles"] if p["label"] == name]
                        assert len(matches) <= 1, "A fixture profile name must be unique"
                        return (current, matches[0]) if matches else None

                    current, added = page.wait(saved, "The graphical profile was not saved")
                    seed_session(
                        native["secret_tool"],
                        env,
                        current,
                        added,
                        fixture.ready["sessions"][principal + ":bearer"]["token"],
                    )
                    page.click({"role": "button", "name": name})

                def choose(title, path=None):
                    interpreter = Path(native["dialog_python"])
                    typelibs = Path(native["dialog_typelibs"])
                    if (
                        not interpreter.is_absolute()
                        or not interpreter.is_file()
                        or not typelibs.is_absolute()
                        or not typelibs.is_dir()
                    ):
                        raise ValueError(
                            "Explicit system GI interpreter and AT-SPI typelibs required"
                        )
                    arguments = [
                        str(interpreter),
                        str(Path(__file__).with_name("ui_native_dialog.py")),
                        "--pid",
                        str(measured["application"]["process_id"]),
                        "--title",
                        title,
                    ]
                    if path is not None:
                        arguments.extend(["--path", str(path)])
                    result = subprocess.run(
                        arguments,
                        env=dict(env, GI_TYPELIB_PATH=str(typelibs)),
                        capture_output=True,
                        text=True,
                        timeout=50,
                    )
                    if result.returncode:
                        (root / "native-dialog-failure.log").write_text(result.stderr)
                        raise RuntimeError(
                            "Native dialog interaction failed; inspect private evidence"
                        )
                    observation = json.loads(result.stdout)
                    page.actions.append({"action": "native-dialog", **observation})
                    return observation

                yield SimpleNamespace(
                    page=page,
                    requests=proxy.requests,
                    errors=proxy.errors,
                    external=[],
                    runtime=measured,
                    engine="WebKitGTK",
                    package=receipt,
                    relay=proxy,
                    rebind=rebind,
                    new_session=new_session,
                    protocol_faults=proxy.protocol_faults,
                    dialog=choose,
                    export=lambda selector, filename: native_export(
                        page, downloads, selector, filename, choose
                    ),
                )
