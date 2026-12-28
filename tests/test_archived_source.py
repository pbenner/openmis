import importlib.util
import io
import os
import subprocess
import tarfile
from pathlib import Path

import pytest

script = Path(__file__).resolve().parents[1] / "tools/fetch_openbis_archived_source.py"
spec = importlib.util.spec_from_file_location("archived_source", script)
archived_source = importlib.util.module_from_spec(spec)
spec.loader.exec_module(archived_source)


def reference_tree(tmp_path):
    tree = tmp_path / "input"
    tree.mkdir()
    (tree / "plain.txt").write_text("source fixture\n")
    (tree / "folder").mkdir()
    (tree / "folder" / "nested.txt").write_text("nested\n")
    (tree / "folder.txt").write_bytes(b"\x00\x01\xff")
    (tree / "executable.sh").write_text("#!/bin/sh\nexit 0\n")
    (tree / "executable.sh").chmod(0o755)
    (tree / "link").symlink_to("plain.txt")
    repository = tmp_path / "reference.git"
    environment = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    subprocess.run(
        ["git", "-c", "init.templateDir=", "init", "--quiet", "--bare", str(repository)],
        check=True,
        env=environment,
    )
    command = ["git", f"--git-dir={repository}", f"--work-tree={tree}"]
    subprocess.run([*command, "add", "--force", "--all"], check=True, env=environment)
    expected = subprocess.run(
        [*command, "write-tree"], check=True, env=environment, capture_output=True, text=True
    ).stdout.strip()
    return tree, expected


def test_source_identity_matches_git_including_modes_links_and_order(tmp_path):
    tree, expected = reference_tree(tmp_path)
    assert archived_source.tree_id(tree) == expected
    (tree / "plain.txt").write_text("changed\n")
    assert archived_source.tree_id(tree) != expected


def test_archive_is_published_only_after_full_tree_verification(tmp_path):
    tree, expected = reference_tree(tmp_path)
    archive_path = tmp_path / "source.tar.gz"
    with tarfile.open(archive_path, "w:gz") as archive:
        archive.add(tree, arcname="source")
    destination = tmp_path / "published"
    archived_source.extract_verified_source(archive_path, destination, expected)
    assert archived_source.tree_id(destination) == expected
    archived_source.extract_verified_source(archive_path, destination, expected)
    (destination / "plain.txt").write_text("local edit\n")
    with pytest.raises(ValueError, match="preserved"):
        archived_source.extract_verified_source(archive_path, destination, expected)
    assert (destination / "plain.txt").read_text() == "local edit\n"


def test_mismatched_archive_is_not_published(tmp_path):
    tree, _ = reference_tree(tmp_path)
    path = tmp_path / "source.tar.gz"
    with tarfile.open(path, "w:gz") as archive:
        archive.add(tree, arcname="source")
    destination = tmp_path / "published"
    with pytest.raises(ValueError, match="identity"):
        archived_source.extract_verified_source(path, destination, "0" * 40)
    assert not destination.exists()


@pytest.mark.parametrize("kind", ["traversal", "external_symlink"])
def test_unsafe_archive_cannot_escape_staging(tmp_path, kind):
    path = tmp_path / "unsafe.tar.gz"
    with tarfile.open(path, "w:gz") as archive:
        member = tarfile.TarInfo("../escaped" if kind == "traversal" else "external")
        if kind == "external_symlink":
            member.type = tarfile.SYMTYPE
            member.linkname = str(tmp_path / "escaped")
            archive.addfile(member)
        else:
            member.size = 3
            archive.addfile(member, io.BytesIO(b"bad"))
    with pytest.raises((ValueError, tarfile.FilterError)):
        archived_source.extract_verified_source(path, tmp_path / "published", "0" * 40)
    assert not (tmp_path / "escaped").exists()
