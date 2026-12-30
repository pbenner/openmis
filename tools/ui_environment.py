"""Verify pinned graphical inputs and inspect the actual native runtime."""

import argparse
import ctypes
import importlib.metadata
import json
import os
import platform
import subprocess
import tarfile
from pathlib import Path

from build_desktop import ASSETS, check_package_permissions, sha256


def load_manifest(path, identity, client):
    value = json.loads(path.read_text())
    if value.get("format") != "openmis.client-environments/1":
        raise ValueError("Unsupported client environment manifest")
    entries = [e for e in value["environments"] if e["id"] == identity and e["client"] == client]
    if len(entries) != 1:
        raise ValueError("Select one declared environment for this client")
    return value, entries[0]


def browser_version(manifest, name, actual):
    if importlib.metadata.version("playwright") != manifest["browser_tools"]["playwright"]:
        raise ValueError("Playwright does not match the pinned client environment")
    if actual != manifest["browser_tools"][name]["version"]:
        raise ValueError("Browser does not match the pinned client environment")


def library_version(soname, prefix):
    library = ctypes.CDLL(soname)
    values = []
    for part in ("major", "minor", "micro"):
        function = getattr(library, prefix + "_get_" + part + "_version")
        function.argtypes, function.restype = [], ctypes.c_uint
        values.append(function())
    return ".".join(map(str, values))


def probe():
    release = {}
    for line in Path("/etc/os-release").read_text().splitlines():
        if "=" in line:
            key, value = line.split("=", 1)
            release[key] = value.strip('"')
    return {
        "distribution": release["ID"],
        "version": release["VERSION_ID"],
        "architecture": platform.machine(),
        "kernel": platform.release(),
        "gtk": library_version("libgtk-3.so.0", "gtk"),
        "webkitgtk": library_version("libwebkit2gtk-4.1.so.0", "webkit"),
        "display": "wayland" if os.environ.get("GDK_BACKEND") == "wayland" else "x11",
    }


def verify_runtime(manifest, environment, measured):
    for field in ("distribution", "version", "architecture", "display"):
        if measured.get(field) != environment[field]:
            raise ValueError("Native environment does not match its declared " + field)
    runtime = manifest["runtimes"][environment["runtime"]]
    for library in ("gtk", "webkitgtk"):
        if measured.get(library) != runtime[library]:
            raise ValueError("Native runtime does not match pinned " + library)


def bound_library_versions(paths, expected):
    # The parent hashes the exact files mapped by its owned application. A
    # namespace helper cannot necessarily traverse that sibling's /proc/root;
    # require the namespace-local files to match those independently read bytes.
    def unchanged():
        if [sha256(Path(path)) for path in paths] != expected:
            raise ValueError("Probe namespace libraries differ from the mapped application files")

    unchanged()
    versions = {
        name: library_version(path, prefix)
        for name, prefix, path in zip(("gtk", "webkitgtk"), ("gtk", "webkit"), paths, strict=True)
    }
    unchanged()
    return versions


def verify_driver(archive, executable, version, root):
    """Bind the actual driver executable to its versioned distribution package."""
    fields = subprocess.check_output(
        ["dpkg-deb", "--field", str(archive), "Package", "Version"], text=True
    )
    identity = dict(line.split(": ", 1) for line in fields.splitlines())
    if identity != {"Package": "webkit2gtk-driver", "Version": version}:
        raise ValueError("WebDriver distribution package does not match its pinned version")
    archive_path = root / "driver-files.tar"
    with archive_path.open("xb") as output:
        subprocess.run(["dpkg-deb", "--fsys-tarfile", str(archive)], stdout=output, check=True)
    with tarfile.open(archive_path) as files:
        member = files.getmember("./usr/bin/WebKitWebDriver")
        if not member.isfile() or not 0 < member.size <= 32 * 1024 * 1024:
            raise ValueError("Invalid packaged WebDriver executable")
        expected = files.extractfile(member).read()
    if executable.read_bytes() != expected:
        raise ValueError("Selected WebDriver differs from its pinned distribution package")
    return {
        "version": version,
        "archive_sha256": sha256(archive),
        "executable_sha256": sha256(executable),
    }


def package(manifest_path, bundle, selected_format, root):
    manifest = json.loads(manifest_path.read_text())
    if manifest.get("result") != "built" or manifest.get("format") != selected_format:
        raise ValueError("An actual successful package build receipt is required")
    name = manifest["package"]["file"]
    if Path(name).name != name:
        raise ValueError("Invalid package receipt filename")
    archive = manifest_path.parent / name
    if sha256(archive) != manifest["package"]["sha256"]:
        raise ValueError("Package content differs from its build receipt")
    assets = {Path(item["path"]).name: item["sha256"] for item in manifest["assets"]}
    if set(assets) != set(ASSETS) or any(sha256(bundle / name) != assets[name] for name in ASSETS):
        raise ValueError("Browser and desktop must use the exact same shared UI build")
    extracted = root / "application"
    if selected_format == "deb":
        subprocess.run(
            ["dpkg-deb", "--extract", str(archive), str(extracted)], check=True, umask=0o022
        )
        launcher = extracted / "usr/bin/openmis"
    else:
        offset = subprocess.check_output([str(archive), "--appimage-offset"], text=True).strip()
        if not offset.isdecimal() or not 0 < int(offset) < archive.stat().st_size:
            raise ValueError("Invalid packaged AppImage filesystem offset")
        with (root / "package-extract.log").open("xb") as log:
            subprocess.run(
                ["unsquashfs", "-no-progress", "-o", offset, "-d", str(extracted), str(archive)],
                stdout=log,
                stderr=subprocess.STDOUT,
                check=True,
                umask=0o022,
            )
        launcher = extracted / "AppRun"
    check_package_permissions(extracted)
    executable = extracted / "usr/bin/openmis-desktop"
    # The package area is immutable for the subsequent application launch. State
    # and caches are supplied separately and never written beside the executable.
    for path in [extracted, *extracted.rglob("*")]:
        if not path.is_symlink():
            path.chmod(0o555 if path.is_dir() or path.stat().st_mode & 0o111 else 0o444)
    return launcher, {
        "package_sha256": sha256(archive),
        "format": selected_format,
        "executable_sha256": sha256(executable),
        "assets": assets,
        "build_runtime": manifest["tools"],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--probe", action="store_true")
    modes.add_argument("--probe-libraries", nargs=2, metavar=("GTK", "WEBKITGTK"))
    parser.add_argument("--library-sha256", nargs=2, metavar=("GTK", "WEBKITGTK"))
    arguments = parser.parse_args()
    if arguments.probe:
        print(json.dumps(probe()))
    else:
        if not arguments.library_sha256:
            parser.error("Mapped library hashes are required for an application runtime probe")
        print(
            json.dumps(bound_library_versions(arguments.probe_libraries, arguments.library_sha256))
        )
