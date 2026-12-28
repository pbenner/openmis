import hashlib
import importlib.util
import io
import struct
import tarfile
import zipfile
from pathlib import Path

import pytest

script = Path(__file__).resolve().parents[1] / "tools/inspect_reference_archive.py"
spec = importlib.util.spec_from_file_location("reference_archive", script)
reference_archive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference_archive)


def archive_fixture(path, entries, kind):
    if kind == "tar":
        with tarfile.open(path, "w:gz") as archive:
            for name, content in entries.items():
                member = tarfile.TarInfo(name)
                member.size = len(content)
                archive.addfile(member, io.BytesIO(content))
    else:
        with zipfile.ZipFile(path, "w") as archive:
            for name, content in entries.items():
                archive.writestr(name, content)
    return hashlib.sha256(path.read_bytes()).hexdigest()


@pytest.mark.parametrize("kind", ["tar", "zip"])
def test_inventory_checks_content_and_extracts_only_selected_members(tmp_path, kind):
    path = tmp_path / "release.archive"
    entries = {"pkg/API.java": b"source", "pkg/LICENSE": b"license", "pkg/app.bin": b"binary"}
    digest = archive_fixture(path, entries, kind)
    destination = tmp_path / "reference with spaces ü"
    report = reference_archive.inspect_archive(path, digest, destination, ["*.java", "*/LICENSE"])
    actual = {entry["name"]: entry["sha256"] for entry in report["entries"]}
    assert actual == {name: hashlib.sha256(data).hexdigest() for name, data in entries.items()}
    assert (destination / "pkg/API.java").read_bytes() == b"source"
    assert (destination / "pkg/LICENSE").read_bytes() == b"license"
    assert not (destination / "pkg/app.bin").exists()
    reference_archive.inspect_archive(path, digest, destination, ["*.java", "*/LICENSE"])
    (destination / "pkg/API.java").write_bytes(b"local edits")
    with pytest.raises(ValueError, match="preserved"):
        reference_archive.inspect_archive(path, digest, destination, ["*.java", "*/LICENSE"])
    assert (destination / "pkg/API.java").read_bytes() == b"local edits"


@pytest.mark.parametrize("kind", ["tar", "zip"])
@pytest.mark.parametrize("name", ["../escape", "/escape", "pkg/../../escape", "pkg\\escape"])
def test_unsafe_names_never_publish_extraction(tmp_path, kind, name):
    path = tmp_path / "unsafe.archive"
    digest = archive_fixture(path, {"ok.txt": b"ok", name: b"unsafe"}, kind)
    destination = tmp_path / "output"
    with pytest.raises(ValueError, match="Unsafe"):
        reference_archive.inspect_archive(path, digest, destination, ["*"])
    assert not destination.exists()
    assert not (tmp_path / "escape").exists()


def test_wrong_checksum_does_not_create_output(tmp_path):
    path = tmp_path / "release.tar.gz"
    archive_fixture(path, {"LICENSE": b"license"}, "tar")
    with pytest.raises(ValueError, match="checksum"):
        reference_archive.inspect_archive(path, "0" * 64, tmp_path / "output", ["*"])
    assert not (tmp_path / "output").exists()


@pytest.mark.parametrize("kind", ["tar", "zip"])
def test_links_are_rejected_without_following_them(tmp_path, kind):
    path = tmp_path / "link.archive"
    if kind == "tar":
        with tarfile.open(path, "w:gz") as archive:
            member = tarfile.TarInfo("link")
            member.type = tarfile.SYMTYPE
            member.linkname = "../escape"
            archive.addfile(member)
    else:
        with zipfile.ZipFile(path, "w") as archive:
            member = zipfile.ZipInfo("link")
            member.create_system = 3
            member.external_attr = 0o120777 << 16
            archive.writestr(member, "../escape")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    with pytest.raises(ValueError, match="Unsupported"):
        reference_archive.inspect_archive(path, digest, tmp_path / "output", ["*"])
    assert not (tmp_path / "output").exists()


def test_unmatched_selection_is_an_error(tmp_path):
    path = tmp_path / "release.zip"
    digest = archive_fixture(path, {"API.java": b"source"}, "zip")
    with pytest.raises(ValueError, match="matched no files"):
        reference_archive.inspect_archive(path, digest, tmp_path / "output", ["*.sql"])
    assert not (tmp_path / "output").exists()


def test_duplicate_license_members_are_preserved_separately(tmp_path):
    path = tmp_path / "fat.jar"
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("LICENSE", "first library")
        with pytest.warns(UserWarning, match="Duplicate"):
            archive.writestr("LICENSE", "second library")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    with pytest.raises(ValueError, match="Duplicate"):
        reference_archive.inspect_archive(path, digest, tmp_path / "strict", ["*"])
    output = tmp_path / "separate"
    report = reference_archive.inspect_archive(path, digest, output, ["*"], True)
    assert report["duplicate_names"] == {"LICENSE": 2}
    assert [(output / name).read_text() for name in report["extracted"]] == [
        "first library",
        "second library",
    ]


def test_repeated_central_directory_reference_retains_content_and_bounds(tmp_path):
    path = tmp_path / "aliased.jar"
    archive_fixture(path, {"LICENSE": b"same physical member"}, "zip")
    data = path.read_bytes()
    end = data.rindex(b"PK\x05\x06")
    header = list(struct.unpack("<4s4H2LH", data[end:]))
    central = data[header[6] : end]
    header[3] += 1
    header[4] += 1
    header[5] += len(central)
    path.write_bytes(data[:end] + central + struct.pack("<4s4H2LH", *header))
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    report = reference_archive.inspect_archive(path, digest, tmp_path / "output", ["*"], True)
    assert report["file_count"] == 2
    assert report["entries"][0]["sha256"] == report["entries"][1]["sha256"]
