"""Attest libraries mapped by the owned packaged application, not just its driver."""

import json
import os
import re
import subprocess
import time
from pathlib import Path

from native_fixture import digest

LIBRARIES = {"gtk": "libgtk-3.so.", "webkitgtk": "libwebkit2gtk-4.1.so."}


def descendants(parent, proc):
    parents = {}
    for path in proc.iterdir():
        if not path.name.isdecimal():
            continue
        try:
            status = (path / "status").read_text()
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
        match = re.search(r"^PPid:\s*(\d+)$", status, re.MULTILINE)
        if match:
            parents[int(path.name)] = int(match[1])
    found, pending = set(), {parent}
    while pending:
        pending = {pid for pid, ppid in parents.items() if ppid in pending} - found
        found.update(pending)
    return found


def mapped_libraries(text):
    libraries = {name: set() for name in LIBRARIES}
    for line in text.splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) != 6 or not fields[5].startswith("/"):
            continue
        path = fields[5]
        for name, prefix in LIBRARIES.items():
            if Path(path).name.startswith(prefix):
                if path.endswith(" (deleted)"):
                    raise ValueError("An application runtime library was deleted after loading")
                libraries[name].add(path)
    if any(len(paths) != 1 for paths in libraries.values()):
        raise ValueError("The application must map exactly one GTK and one WebKitGTK library")
    return {name: next(iter(paths)) for name, paths in libraries.items()}


def application_runtime(
    parent, executable, python, environment, cwd, proc=Path("/proc"), *, probe_prefix=()
):
    """Only inspect descendants of the owned driver with the exact packaged executable."""
    deadline = time.monotonic() + 30
    while True:
        matches = []
        for pid in descendants(parent, proc):
            try:
                if (proc / str(pid) / "exe").samefile(executable):
                    matches.append(pid)
            except (FileNotFoundError, ProcessLookupError, PermissionError):
                continue
        if len(matches) == 1:
            break
        if len(matches) > 1 or time.monotonic() >= deadline:
            raise ValueError("Cannot identify exactly one owned packaged application process")
        time.sleep(0.1)
    process = proc / str(matches[0])
    if digest(process / "exe") != digest(executable):
        raise ValueError("The running executable differs from the extracted package")
    libraries = mapped_libraries((process / "maps").read_text())
    paths = {name: process / "root" / path.lstrip("/") for name, path in libraries.items()}
    hashes = {name: digest(path) for name, path in paths.items()}
    # AppRun can adjust its loader search path. Read only the loader setting from
    # this owned process; never persist its complete environment or credentials.
    probe_env = dict(environment)
    loader = [
        item.split(b"=", 1)[1]
        for item in (process / "environ").read_bytes().split(b"\0")
        if item.startswith(b"LD_LIBRARY_PATH=")
    ]
    # A configured namespace supplies its own loader/dependency environment.
    # Applying guest paths before launching its host-side namespace executable
    # would mix the host loader with another distribution's libc.
    if loader and not probe_prefix:
        probe_env["LD_LIBRARY_PATH"] = os.fsdecode(loader[0])
    output = subprocess.check_output(
        [
            *probe_prefix,
            python,
            str(Path(__file__).with_name("ui_environment.py")),
            "--probe-libraries",
            *[libraries[name] if probe_prefix else str(paths[name]) for name in LIBRARIES],
            "--library-sha256",
            *[hashes[name] for name in LIBRARIES],
        ],
        env=probe_env,
        cwd=cwd,
        text=True,
        timeout=30,
    )
    versions = json.loads(output)
    if hashes != {name: digest(path) for name, path in paths.items()}:
        raise ValueError("A mapped runtime library changed while it was inspected")
    return {
        "process_id": matches[0],
        "versions": versions,
        "libraries": {name: {"path": libraries[name], "sha256": hashes[name]} for name in paths},
        "executable_sha256": digest(process / "exe"),
        "measurement": "Exact libraries mapped by the owned packaged application process",
    }


def verify_application_runtime(manifest, selected, measured):
    expected = manifest["runtimes"][selected.get("application_runtime", selected["runtime"])]
    for name in LIBRARIES:
        if measured["versions"].get(name) != expected[name]:
            raise ValueError("Application runtime does not match pinned " + name)
