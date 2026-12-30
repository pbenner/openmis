"""Exercise the packaged application with repository sources hidden by its mount namespace."""

import json
import os
import shutil
from copy import deepcopy
from pathlib import Path
from tempfile import mkdtemp

from native_fixture import digest, write_json
from ui_actions import heading


def configure(settings, fixture):
    settings = deepcopy(settings)
    native = settings["native"]
    checkout = Path(__file__).resolve().parent.parent
    parent = Path(native["relocation_parent"])
    if not parent.is_absolute() or not parent.is_dir() or parent.is_relative_to(checkout):
        raise ValueError("An explicit relocation parent outside the checkout is required")
    root = Path(mkdtemp(prefix="openmis packaged relocation ü ", dir=parent))
    if font_config := native.get("environment", {}).get("FONTCONFIG_FILE"):
        destination = root / "fonts.conf"
        shutil.copyfile(font_config, destination)
        native["environment"]["FONTCONFIG_FILE"] = str(destination)
    prefix = native["command_prefix"]
    if not prefix or Path(prefix[0]).name != "bwrap" or prefix[-1] != "--":
        raise ValueError("Relocation requires the configured private mount namespace")
    runtime_roots = [Path(p) for p in native["relocation_runtime_roots"]]
    if not runtime_roots or any(
        not p.is_absolute()
        or not p.is_dir()
        or p.is_symlink()
        or not p.is_relative_to(checkout / ".cache")
        or p == checkout / ".cache"
        for p in runtime_roots
    ):
        raise ValueError("Explicit cached runtime directories, separate from source, are required")
    # Probe host prerequisites before hiding the checkout. Only the driver and
    # its actual packaged application enter the source-free namespace.
    # AppImage drivers can use their bundled libraries while the prerequisite
    # probe measures the distribution. Preserve that explicitly separate probe.
    native.setdefault("probe_prefix", prefix)
    prefix = prefix[:-1] + ["--tmpfs", str(checkout)]
    for path in runtime_roots:
        prefix.extend(["--ro-bind", str(path), str(path)])
    prefix.extend(["--bind", "{root}", "{root}", "--bind", "{session}", "{session}"])
    prefix.extend(
        ["--bind", str(root), str(root), "--ro-bind", "{application}", "{application}", "--"]
    )
    native.update(
        command_prefix=prefix,
        client_root=str(root / "native-client"),
        seed_initial_session=False,
    )
    write_json(
        fixture.root / "relocation-location.json", {"root": str(root), "checkout": str(checkout)}
    )
    return settings


def inventory(root):
    return {
        str(p.relative_to(root)): digest(p)
        for p in root.rglob("*")
        if p.is_file() and not p.is_symlink()
    }


def mount_unescape(value):
    for escaped, literal in [("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")]:
        value = value.replace(escaped, literal)
    return value


def run(fixture, client, connected):
    page = connected.page
    location = json.loads((fixture.root / "relocation-location.json").read_text())
    checkout, root = Path(location["checkout"]), Path(location["root"])
    application = root / "native-client/application"
    process = Path("/proc") / str(connected.runtime["application"]["process_id"])
    observed_root = process / "root"
    source_paths = [checkout / name for name in ("crates", "tools", "python", "Cargo.toml")]
    assert all(not (observed_root / str(p).lstrip("/")).exists() for p in source_paths)
    mounts = [line.split() for line in (process / "mountinfo").read_text().splitlines()]
    app_mount = [row for row in mounts if mount_unescape(row[4]) == str(application)]
    # Bind mounts can be stacked at the same path. Inspect the effective mount
    # through the application's root rather than assuming a single mount row.
    readonly = os.statvfs(observed_root / str(application).lstrip("/")).f_flag & os.ST_RDONLY
    assert app_mount and readonly
    cwd = (process / "cwd").resolve()
    assert not cwd.is_relative_to(checkout) and not application.is_relative_to(checkout)
    assert " " in str(application) and "ü" in str(application)
    before = inventory(application)
    assert before
    page.visible(heading("Sign in to your workspace"))
    page.screenshot(fixture.root / "relocated-login.png")
    connected.new_session("Relocated acceptance workspace")
    page.visible(heading("Your account"))
    page.click({"role": "link", "name": "Metadata models"})
    page.visible(heading("Metadata models"))
    page.screenshot(fixture.root / "relocated-workspace.png")
    assert inventory(application) == before
    page.collect_diagnostics()
    assert not page.errors and not page.external
    proof = {
        "login_visible": True,
        "workspace_operable": True,
        "application_directory_writes": [],
        "source_checkout_reads": [],
        "asset_failures": [],
        "measurement": "Source paths absent in the application mount namespace; application mount read-only and content hashes unchanged",
        "hidden_source_paths": [str(p) for p in source_paths],
        "application": str(application),
        "working_directory": str(cwd),
        "application_files": before,
    }
    return {
        **{
            name: proof
            for name in (
                "without_checkout",
                "unrelated_cwd",
                "read_only_application",
                "spaces_and_unicode",
            )
        },
        "all_relocation_conditions_verified_together": True,
    }
