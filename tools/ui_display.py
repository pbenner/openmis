"""Owned virtual displays with private X authorization or a private Wayland socket."""

import json
import secrets
import socket
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path

from ui_webdriver import stop_group


def activate_environment(gdbus, env):
    """Give services on this owned bus the display authorization of its clients."""
    values = {
        name: env.get(name, "")
        for name in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "GDK_BACKEND")
    }
    subprocess.run(
        [
            gdbus,
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.UpdateActivationEnvironment",
            json.dumps(values),
        ],
        env=env,
        capture_output=True,
        check=True,
        timeout=10,
    )


def expand(values, replacements):
    result = []
    for value in values:
        for key, replacement in replacements.items():
            value = value.replace("{" + key + "}", str(replacement))
        result.append(value)
    return result


@contextmanager
def display(settings, backend, root, env):
    if backend not in {"x11", "wayland"}:
        raise ValueError("An explicit X11 or Wayland display is required")
    env = dict(env, GDK_BACKEND=backend)
    authority = root / "Xauthority"
    if backend == "x11":
        number = 1000 + secrets.randbelow(30_000)
        selected = ":" + str(number)
        address = "\0/tmp/.X11-unix/X" + str(number)
        env.update(DISPLAY=selected, XAUTHORITY=str(authority))
        result = subprocess.run(
            [settings["xauth"], "-f", str(authority), "source", "-"],
            input=f"add {selected} MIT-MAGIC-COOKIE-1 {secrets.token_hex(16)}\n",
            text=True,
            env=env,
            capture_output=True,
        )
        if result.returncode:
            raise RuntimeError("Private X authorization could not be created")
    else:
        selected = "openmis-" + secrets.token_hex(8)
        address = str(Path(env["XDG_RUNTIME_DIR"]) / selected)
        env["WAYLAND_DISPLAY"] = selected
        env.pop("DISPLAY", None)
    values = {
        "root": root,
        "runtime": env["XDG_RUNTIME_DIR"],
        "display": selected,
        "authority": authority,
    }
    command = expand(settings["command"], values)
    with (root / "display.log").open("xb") as log:
        process = subprocess.Popen(
            command,
            env=env,
            cwd=root,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        try:
            deadline = time.monotonic() + 30
            while True:
                if process.poll() is not None:
                    raise RuntimeError("Owned display exited during startup; inspect display.log")
                with socket.socket(socket.AF_UNIX) as probe:
                    probe.settimeout(0.1)
                    try:
                        probe.connect(address)
                        break
                    except (OSError, TimeoutError):
                        pass
                if time.monotonic() >= deadline:
                    raise RuntimeError("Owned display did not become ready")
                time.sleep(0.05)
            yield env
        finally:
            stop_group(process)
