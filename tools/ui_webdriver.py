"""Bounded W3C WebDriver transport for the actual packaged WebKitGTK process."""

import base64
import json
import os
import signal
import subprocess
import time
from contextlib import contextmanager
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

ELEMENT = "element-6066-11e4-a52e-4f735466cecf"
MAX_REPLY = 16 * 1024 * 1024


class DriverError(RuntimeError):
    pass


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


class WebDriver:
    def __init__(self, endpoint, timeout=60):
        parsed = urlsplit(endpoint)
        if (
            parsed.scheme != "http"
            or parsed.hostname not in {"127.0.0.1", "::1"}
            or parsed.port is None
            or parsed.username
            or parsed.password
            or parsed.query
            or parsed.fragment
            or parsed.path not in {"", "/"}
        ):
            raise ValueError("WebDriver requires an explicit literal loopback HTTP endpoint")
        self.endpoint, self.timeout = endpoint.rstrip("/"), timeout
        self.http = build_opener(ProxyHandler({}), NoRedirect())
        self.session = None
        self.capabilities = None

    def request(self, method, path, value=None):
        if not path.startswith("/") or path.startswith("//"):
            raise ValueError("Invalid WebDriver resource")
        request = Request(
            self.endpoint + path,
            method=method,
            data=None if value is None else json.dumps(value).encode(),
            headers={"Content-Type": "application/json"},
        )
        try:
            response = self.http.open(request, timeout=self.timeout)
        except HTTPError as error:
            response = error
        with response:
            raw = response.read(MAX_REPLY + 1)
            if len(raw) > MAX_REPLY:
                raise DriverError("WebDriver response exceeds the evidence budget")
            try:
                result = json.loads(raw)["value"]
            except (ValueError, KeyError, TypeError):
                raise DriverError("Invalid WebDriver response") from None
            if response.status >= 300 or isinstance(result, dict) and "error" in result:
                # Remote messages can contain submitted input. Preserve the code,
                # never a potentially sensitive form value or arbitrary message.
                code = result.get("error") if isinstance(result, dict) else None
                if not isinstance(code, str) or code not in {
                    "no such element",
                    "stale element reference",
                    "invalid session id",
                    "session not created",
                    "element not interactable",
                    "timeout",
                    "javascript error",
                    "invalid argument",
                    "unknown command",
                    "unknown error",
                    "script timeout",
                    "no such window",
                }:
                    code = "driver request failed"
                raise DriverError(f"WebDriver: {code}")
            return result

    def start(self, executable, arguments):
        if self.session is not None:
            raise DriverError("WebDriver session is already active")
        result = self.request(
            "POST",
            "/session",
            {
                "capabilities": {
                    "alwaysMatch": {
                        "browserName": "wry",
                        "webkitgtk:browserOptions": {
                            "binary": str(executable),
                            "args": list(arguments),
                        },
                    }
                }
            },
        )
        self.session = result["sessionId"]
        self.capabilities = result["capabilities"]
        if self.capabilities.get("browserName") != "wry":
            self.close()
            raise DriverError("The driver did not launch the native Wry application")
        self.call("POST", "/timeouts", {"script": 30_000, "pageLoad": 120_000, "implicit": 0})

    def call(self, method, resource, value=None):
        if self.session is None:
            raise DriverError("No native application session")
        return self.request(method, "/session/" + self.session + resource, value)

    def evaluate(self, script, arguments=()):
        return self.call("POST", "/execute/sync", {"script": script, "args": list(arguments)})

    def navigate(self, uri):
        self.call("POST", "/url", {"url": uri})

    def screenshot(self, path):
        raw = base64.b64decode(self.call("GET", "/screenshot"), validate=True)
        if not raw.startswith(b"\x89PNG\r\n\x1a\n"):
            raise DriverError("WebDriver screenshot is not PNG")
        path.write_bytes(raw)

    def click(self, element):
        # WebKit's automatic bottom-edge scrolling can race late-rendered
        # panels. Center and observe the actual hit target before one native
        # click; never retry a potentially submitted action.
        deadline, previous, stable = time.monotonic() + 10, None, 0
        while time.monotonic() < deadline:
            geometry = self.evaluate(
                """
const target=arguments[0];target.scrollIntoView({block:'center',inline:'center'});
const r=target.getBoundingClientRect(),x=r.left+r.width/2,y=r.top+r.height/2;
const hit=document.elementFromPoint(x,y);
return hit && (hit===target || target.contains(hit)) ? [r.x,r.y,r.width,r.height] : null;
""",
                [element],
            )
            stable = stable + 1 if geometry and geometry == previous else 0
            if stable >= 2:
                break
            previous = geometry
            time.sleep(0.05)
        else:
            raise DriverError("Native click target did not become stable and unobscured")
        self.call("POST", "/element/" + element[ELEMENT] + "/click", {})

    def fill(self, element, text):
        route = "/element/" + element[ELEMENT]
        self.call("POST", route + "/clear", {})
        self.type_text(element, text)

    def key(self, value):
        self.call(
            "POST",
            "/actions",
            {
                "actions": [
                    {
                        "type": "key",
                        "id": "keyboard",
                        "actions": [
                            {"type": "keyDown", "value": value},
                            {"type": "keyUp", "value": value},
                        ],
                    }
                ]
            },
        )

    def chord(self, modifier, key):
        self.call(
            "POST",
            "/actions",
            {
                "actions": [
                    {
                        "type": "key",
                        "id": "keyboard",
                        "actions": [
                            {"type": "keyDown", "value": modifier},
                            {"type": "keyDown", "value": key},
                            {"type": "keyUp", "value": key},
                            {"type": "keyUp", "value": modifier},
                        ],
                    }
                ]
            },
        )

    def type_text(self, element, text):
        # WebKit's element send-keys drops literal LF characters. Dispatch the
        # actual Return key between lines so textarea input retains line breaks.
        for index, line in enumerate(text.split("\n")):
            if index:
                self.key("\ue007")
            self.call(
                "POST",
                "/element/" + element[ELEMENT] + "/value",
                {"text": line, "value": list(line)},
            )

    def close(self):
        if self.session is not None:
            session, self.session = self.session, None
            self.request("DELETE", "/session/" + session)


def stop_group(process):
    """Terminate this owned driver session and any application children it started."""
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        pass
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait(timeout=5)


@contextmanager
def native_driver(command, env, cwd, log, endpoint, executable, arguments):
    if not command or not all(isinstance(part, str) and part for part in command):
        raise ValueError("An explicit WebDriver command array is required")
    with log.open("xb") as stream:
        process = subprocess.Popen(
            command,
            env=env,
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            stdout=stream,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        driver = WebDriver(endpoint)
        driver.process_id = process.pid
        try:
            deadline = time.monotonic() + 30
            while True:
                if process.poll() is not None:
                    raise DriverError("Native WebDriver exited during startup; inspect its log")
                try:
                    status = driver.request("GET", "/status")
                    if status.get("ready"):
                        break
                except (OSError, URLError):
                    pass
                if time.monotonic() >= deadline:
                    raise DriverError("Native WebDriver startup timed out")
                time.sleep(0.1)
            driver.start(executable, arguments)
            yield driver
        finally:
            try:
                driver.close()
            finally:
                stop_group(process)
