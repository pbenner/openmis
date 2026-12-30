"""Client evidence must bind a declared environment and the same built UI."""

import hashlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
from ui_environment import bound_library_versions, load_manifest, package, verify_runtime  # noqa: E402
from ui_runtime import mapped_libraries, verify_application_runtime  # noqa: E402


def test_native_runtime_mismatch_is_not_relabelled_as_another_environment():
    manifest_path = Path(__file__).parents[1] / "fixtures/manifests/client-environments.json"
    manifest, selected = load_manifest(manifest_path, "ubuntu-24.04-x11-deb", "desktop")
    measured = {
        "distribution": "ubuntu",
        "version": "24.04",
        "architecture": "x86_64",
        "display": "x11",
        "gtk": "3.24.41",
        "webkitgtk": "2.52.6",
    }
    verify_runtime(manifest, selected, measured)
    for field, value in [
        ("version", "22.04"),
        ("display", "wayland"),
        ("gtk", "3.24.33"),
        ("webkitgtk", "2.50.4"),
        ("architecture", "aarch64"),
    ]:
        with pytest.raises(ValueError, match="match"):
            verify_runtime(manifest, selected, measured | {field: value})
    with pytest.raises(ValueError, match="declared"):
        load_manifest(manifest_path, "ubuntu-24.04-x11-deb", "browser")


def test_changed_package_is_rejected_before_it_is_extracted_or_executed(tmp_path):
    (tmp_path / "changed.deb").write_bytes(b"not the recorded package")
    receipt = tmp_path / "manifest.json"
    receipt.write_text(
        json.dumps(
            {
                "result": "built",
                "format": "deb",
                "package": {
                    "file": "changed.deb",
                    "sha256": "0" * 64,
                },
            }
        )
    )
    with pytest.raises(ValueError, match="differs"):
        package(receipt, tmp_path, "deb", tmp_path)
    assert not (tmp_path / "application").exists()


def test_appimage_versions_are_checked_against_its_bundled_runtime():
    manifest_path = Path(__file__).parents[1] / "fixtures/manifests/client-environments.json"
    manifest, selected = load_manifest(manifest_path, "ubuntu-24.04-x11-appimage", "desktop")
    measured = {"versions": {"gtk": "3.24.33", "webkitgtk": "2.50.4"}}
    verify_application_runtime(manifest, selected, measured)
    with pytest.raises(ValueError, match="Application runtime"):
        verify_application_runtime(
            manifest, selected, {"versions": {"gtk": "3.24.41", "webkitgtk": "2.52.6"}}
        )


def test_mapped_libraries_preserve_spaces_and_reject_missing_duplicate_or_deleted_runtime():
    paths = [
        "/owned package ü/usr/lib/libgtk-3.so.0.2400.33",
        "/owned package ü/usr/lib/libwebkit2gtk-4.1.so.0.19.4",
    ]
    lines = ["1000-2000 r-xp 0000 00:01 123 " + path for path in paths]
    assert mapped_libraries("\n".join(lines + lines)) == dict(
        zip(("gtk", "webkitgtk"), paths, strict=True)
    )
    for changed in [
        lines[:1],
        [lines[0], lines[1] + " (deleted)"],
        [*lines, lines[0].replace("/owned package ü/", "/another/")],
    ]:
        with pytest.raises(ValueError, match="library|libraries"):
            mapped_libraries("\n".join(changed))


def test_namespace_probe_rejects_different_library_bytes_before_loading(tmp_path, monkeypatch):
    paths = [tmp_path / name for name in ("gtk.so", "webkit.so")]
    for path in paths:
        path.write_bytes(b"another runtime")

    def forbidden(*_args):
        pytest.fail("A library differing from the attested process must not be loaded")

    monkeypatch.setattr("ui_environment.library_version", forbidden)
    with pytest.raises(ValueError, match="differ from the mapped"):
        bound_library_versions(paths, ["0" * 64, "0" * 64])


def test_namespace_probe_rejects_library_replacement_during_measurement(tmp_path, monkeypatch):
    paths = [tmp_path / name for name in ("gtk.so", "webkit.so")]
    for path in paths:
        path.write_bytes(b"attested runtime")
    expected = [hashlib.sha256(path.read_bytes()).hexdigest() for path in paths]

    def replaced(_path, prefix):
        if prefix == "webkit":
            paths[0].write_bytes(b"replaced runtime")
        return "1.2.3"

    monkeypatch.setattr("ui_environment.library_version", replaced)
    with pytest.raises(ValueError, match="differ from the mapped"):
        bound_library_versions(paths, expected)
