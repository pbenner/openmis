"""Build Linux packages on the declared baseline with explicit inputs and receipts."""

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import time
from pathlib import Path

TAURI_VERSION = "2.13.1"
ASSETS = ("index.html", "app.js", "style.css", "openmis_ui.js", "openmis_ui_bg.wasm")


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1_048_576), b""):
            digest.update(chunk)
    return digest.hexdigest()


def absolute(value, *, exists=True):
    path = Path(value)
    if not path.is_absolute():
        raise ValueError("Build paths must be explicit absolute paths")
    return path.resolve(strict=exists)


def baseline(values, architecture):
    if (values.get("ID"), values.get("VERSION_ID"), architecture) != (
        "ubuntu",
        "22.04",
        "x86_64",
    ):
        raise ValueError("Desktop releases must be built on x86-64 Ubuntu 22.04")


def glibc_requirement(text):
    versions = {tuple(map(int, match.split("."))) for match in re.findall(r"GLIBC_([0-9.]+)", text)}
    if not versions or max(versions) > (2, 35):
        raise ValueError("Executable exceeds the supported GLIBC 2.35 baseline")
    return ".".join(map(str, max(versions)))


def output(command, *, cwd=None, env=None):
    return subprocess.check_output(command, cwd=cwd, env=env, text=True).strip()


def stage_assets(source, destination):
    if any(p.is_symlink() for p in (destination.parent, destination, destination / "assets")):
        raise ValueError("Desktop asset destination must not use symlink directories")
    wanted = {"index.html", *["assets/" + name for name in ASSETS if name != "index.html"]}
    existing = {str(p.relative_to(destination)) for p in destination.rglob("*") if p.is_file()}
    if existing - wanted:
        raise ValueError("Desktop asset destination contains files not owned by the UI build")
    for name in ASSETS:
        origin = source / name
        if not origin.is_file() or origin.is_symlink():
            raise ValueError(f"Shared UI asset is missing or is a symlink: {name}")
    records = []
    for name in ASSETS:
        origin = source / name
        target = destination / (name if name == "index.html" else "assets/" + name)
        target.parent.mkdir(parents=True, exist_ok=True)
        if target.is_symlink():
            raise ValueError("Desktop asset destination must not contain symlink files")
        if origin.resolve() != target.resolve():
            if not target.is_file() or sha256(origin) != sha256(target):
                shutil.copyfile(origin, target)
        records.append({"path": str(target.relative_to(destination)), "sha256": sha256(target)})
    return records


def package_inputs(root, destination):
    """Normalize owned resource copies without changing checkout permissions."""
    if destination.is_symlink():
        raise ValueError("Package input directory must not be a symlink")
    destination.mkdir(parents=True, exist_ok=True)
    resources = {
        "openmis": ("packaging/openmis", 0o755),
        "runtime.json": ("packaging/runtime.json", 0o644),
        "icon.png": ("icons/icon.png", 0o644),
    }
    for name, (relative, mode) in resources.items():
        origin = root / "crates/desktop" / relative
        target = destination / name
        if origin.is_symlink() or target.is_symlink():
            raise ValueError("Package resources must not be symlinks")
        if not target.is_file() or sha256(origin) != sha256(target):
            shutil.copyfile(origin, target)
        target.chmod(mode)
    files = {
        "/usr/bin/openmis": str(destination / "openmis"),
        "/usr/share/openmis-desktop/runtime.json": str(destination / "runtime.json"),
    }
    return {
        "bundle": {
            "icon": [str(destination / "icon.png")],
            "linux": {
                "deb": {"files": files},
                "appimage": {"files": files},
            },
        }
    }


def check_package_permissions(root):
    """The packaging account must not be the only user able to run the result."""
    for path in [root, *root.rglob("*")]:
        if path.is_symlink():
            continue
        mode = stat.S_IMODE(path.stat().st_mode)
        required = 0o555 if path.is_dir() or mode & 0o111 else 0o444
        if mode & required != required or mode & 0o6022:
            raise ValueError(f"Unsafe package permissions {mode:04o}: {path.relative_to(root)}")


def build(args):
    root = absolute(args.root)
    destination = absolute(args.output, exists=False)
    ui = absolute(args.ui_bundle)
    target = absolute(args.build_directory, exists=False)
    tauri = absolute(args.tauri)
    appimage_runtime = absolute(args.appimage_runtime) if args.appimage_runtime else None
    if appimage_runtime and (args.format != "appimage" or not appimage_runtime.is_file()):
        raise ValueError("An explicit runtime file is supported only for AppImage builds")
    if destination.exists() or root.is_relative_to(destination) or ui.is_relative_to(destination):
        raise ValueError("Output must be a fresh directory that does not contain build inputs")
    if target == root or root.is_relative_to(target) or target.is_relative_to(destination):
        raise ValueError("Build cache must be separate from source and final output")
    for key in (
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_LIBDIR",
        "PKG_CONFIG_SYSROOT_DIR",
        "LIBRARY_PATH",
        "LD_LIBRARY_PATH",
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
    ):
        if os.environ.get(key):
            raise ValueError(f"Clear {key} before a baseline release build")
    os_release = {}
    for line in Path("/etc/os-release").read_text().splitlines():
        if "=" in line:
            key, value = line.split("=", 1)
            os_release[key] = value.strip('"')
    baseline(os_release, platform.machine())
    cli_version = output([str(tauri), "--version"])
    if cli_version != "tauri-cli " + TAURI_VERSION:
        raise ValueError(f"Use the pinned Tauri CLI {TAURI_VERSION}")
    versions = {
        "gtk": output(["pkg-config", "--modversion", "gtk+-3.0"]),
        "webkitgtk": output(["pkg-config", "--modversion", "webkit2gtk-4.1"]),
        "rust": output(["rustc", "--version"], cwd=root),
        "tauri": cli_version,
        "tauri_sha256": sha256(tauri),
        "driver_sha256": sha256(Path(__file__)),
    }
    if appimage_runtime:
        versions["appimage_runtime_sha256"] = sha256(appimage_runtime)
    destination.mkdir(parents=True)
    assets = stage_assets(ui, root / "dist/desktop")
    overrides = package_inputs(root, target / "openmis-packaging")
    env = os.environ | {"CARGO_TARGET_DIR": str(target)}
    if appimage_runtime:
        env["LDAI_RUNTIME_FILE"] = str(appimage_runtime)
    elif env.get("LDAI_RUNTIME_FILE"):
        raise ValueError("Select the AppImage runtime with --appimage-runtime")
    command = [
        str(tauri),
        "build",
        "--verbose",
        "--ci",
        "--bundles",
        args.format,
        "--config",
        json.dumps(overrides),
        "--",
        "--locked",
    ]
    started = time.time_ns()
    with (destination / "build.log").open("w") as log:
        subprocess.run(
            command,
            cwd=root / "crates/desktop",
            env=env,
            stdout=log,
            stderr=subprocess.STDOUT,
            umask=0o022,
            check=True,
        )
    binary = target / "release/openmis-desktop"
    required = glibc_requirement(output(["readelf", "--version-info", str(binary)]))
    runtime = json.loads(output([str(binary), "--runtime-check"], cwd=destination))
    suffix = ".deb" if args.format == "deb" else ".AppImage"
    candidates = [
        p
        for p in (target / "release/bundle" / args.format).glob("*" + suffix)
        if p.stat().st_mtime_ns >= started
    ]
    if len(candidates) != 1:
        raise ValueError("Bundler did not produce exactly one fresh package")
    package = destination / candidates[0].name
    shutil.copy2(candidates[0], package)
    shutil.copy2(binary, destination / binary.name)
    shutil.copy2(target / "openmis-packaging/openmis", destination / "openmis")
    shutil.copy2(target / "openmis-packaging/runtime.json", destination / "runtime.json")
    # Inspect the actual package, including its relocatable launcher. This check is
    # headless and does not qualify the graphical distribution/display matrix.
    extracted = destination / "extracted"
    if args.format == "deb":
        subprocess.run(
            ["dpkg-deb", "--extract", str(package), str(extracted)], check=True, umask=0o022
        )
        launch = extracted / "usr/bin/openmis"
    else:
        # The AppImage runtime intentionally extracts into a private mode-0700
        # directory. Inspect SquashFS itself to retain the packaged root mode.
        offset = output([str(package), "--appimage-offset"])
        if not offset.isdecimal() or not 0 < int(offset) < package.stat().st_size:
            raise ValueError("Invalid AppImage filesystem offset")
        with (destination / "extract.log").open("w") as log:
            subprocess.run(
                ["unsquashfs", "-no-progress", "-o", offset, "-d", str(extracted), str(package)],
                cwd=destination,
                stdout=log,
                stderr=subprocess.STDOUT,
                check=True,
                umask=0o022,
            )
        launch = extracted / "AppRun"
    check_package_permissions(extracted)
    packaged_runtime = json.loads(output([str(launch), "--runtime-check"], cwd=destination))
    if packaged_runtime != runtime:
        raise ValueError("Packaged launcher does not run the verified binary")
    manifest = {
        "schema_version": 1,
        "result": "built",
        "scope": "Baseline build and headless package relocation; graphical acceptance is separate",
        "format": args.format,
        "baseline": {
            "distribution": os_release["ID"],
            "version": os_release["VERSION_ID"],
            "architecture": platform.machine(),
        },
        "tools": versions,
        "runtime": runtime,
        "maximum_required_glibc": required,
        "package": {
            "file": package.name,
            "sha256": sha256(package),
            "bytes": package.stat().st_size,
        },
        "binary": {"file": binary.name, "sha256": sha256(binary)},
        "assets": assets,
        "package_permissions": "checked: readable/traversable by all users; no privileged or writable shared files",
        "source_inputs": {
            str(p.relative_to(root)): sha256(p)
            for directory in [
                root / "crates/desktop",
                root / "crates/ui",
                root / "crates/contracts",
                root / "specs/001-openmis-foundation/contracts",
            ]
            for p in sorted(directory.rglob("*"))
            if p.is_file()
            and not p.is_symlink()
            and not p.is_relative_to(root / "crates/desktop/gen")
            and not p.is_relative_to(root / "crates/desktop/permissions/autogenerated")
        },
        "workspace_manifest_sha256": sha256(root / "Cargo.toml"),
        "toolchain_manifest_sha256": sha256(root / "rust-toolchain.toml"),
        "cargo_lock_sha256": sha256(root / "Cargo.lock"),
    }
    (destination / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"Desktop {args.format} package built: {package}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--format", choices=["deb", "appimage"], required=True)
    parser.add_argument(
        "--appimage-runtime", help="Explicit local runtime; its SHA-256 is recorded"
    )
    for key in ("root", "output", "ui-bundle", "build-directory", "tauri"):
        parser.add_argument("--" + key, required=True)
    args = parser.parse_args()
    try:
        build(args)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Desktop build failed: {error}\nNo package acceptance was recorded.\n")


if __name__ == "__main__":
    main()
