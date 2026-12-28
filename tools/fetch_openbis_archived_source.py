#!/usr/bin/env python3
"""Check and download the exact openBIS 7.0.0 source snapshot from Software Heritage."""

import argparse
import hashlib
import json
import os
import stat
import sys
import tarfile
import tempfile
from pathlib import Path
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parents[1]
REFERENCES = ROOT / "references" / "openbis"


def get_json(url):
    with urlopen(url, timeout=30) as response:
        return json.load(response)


def tree_id(directory):
    """Verify ordinary Git object identity, including filenames, modes and symlinks."""
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError(f"Expected a real source directory: {directory}")
    entries = []
    for path in directory.iterdir():
        mode = path.lstat().st_mode
        name = os.fsencode(path.name)
        if stat.S_ISDIR(mode):
            object_mode = "40000"
            digest = bytes.fromhex(tree_id(path))
            sort_name = name + b"/"
        elif stat.S_ISREG(mode):
            object_mode = "100755" if mode & stat.S_IXUSR else "100644"
            size = path.stat().st_size
            blob = hashlib.sha1(f"blob {size}\0".encode(), usedforsecurity=False)
            with path.open("rb") as source:
                while chunk := source.read(4 * 1024 * 1024):
                    blob.update(chunk)
            digest = blob.digest()
            sort_name = name
        elif stat.S_ISLNK(mode):
            object_mode = "120000"
            target = os.fsencode(os.readlink(path))
            digest = hashlib.sha1(
                f"blob {len(target)}\0".encode() + target, usedforsecurity=False
            ).digest()
            sort_name = name
        else:
            raise ValueError(f"Unsupported source-tree entry: {path}")
        entries.append((sort_name, object_mode.encode() + b" " + name + b"\0" + digest))
    content = b"".join(entry for _, entry in sorted(entries))
    return hashlib.sha1(
        f"tree {len(content)}\0".encode() + content, usedforsecurity=False
    ).hexdigest()


def extract_verified_source(archive_path, destination, expected_tree):
    """Publish a safely extracted snapshot only after its complete tree matches the pin."""
    if destination.exists() or destination.is_symlink():
        if destination.is_symlink() or not destination.is_dir():
            raise ValueError("Existing source destination is not a directory; path preserved")
        if tree_id(destination) != expected_tree:
            raise ValueError("Existing source identity differs from the pin; local files preserved")
        return
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".extract-", dir=destination.parent) as temporary:
        staging = Path(temporary)
        with tarfile.open(archive_path, "r:gz") as archive:
            archive.extractall(staging, filter="data")
        candidates = [staging]
        children = list(staging.iterdir())
        if len(children) == 1 and children[0].is_dir() and not children[0].is_symlink():
            candidates.append(children[0])
        for candidate in candidates:
            if tree_id(candidate) == expected_tree:
                candidate.rename(destination)
                return
        raise ValueError("Extracted source-tree identity does not match the pinned directory")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--verify-only", action="store_true", help="Verify an extracted tree offline"
    )
    args = parser.parse_args()
    info_path = REFERENCES / "software-heritage.json"
    info = json.loads(info_path.read_text())
    releases = json.loads((REFERENCES / "sources.lock.json").read_text())["releases"]
    expected = next((r for r in releases if r["version"] == info["version"]), None)
    if expected is None or info["commit"] != expected["commit"]:
        raise ValueError("Archived revision does not match the source lock")
    source_tree = REFERENCES / "archived" / info["version"]
    if args.verify_only:
        actual = tree_id(source_tree)
        if actual != info["directory"]:
            raise ValueError("Local source tree differs from the pinned directory; files preserved")
        print(f"Verified {source_tree}: {actual}")
        return 0
    revision = get_json(
        "https://archive.softwareheritage.org/api/1/revision/" + info["commit"] + "/"
    )
    if revision["id"] != info["commit"] or revision["directory"] != info["directory"]:
        raise ValueError("Software Heritage revision/directory identity mismatch")
    status = get_json(info["vault_endpoint"])
    info["vault_response"] = status
    info_path.write_text(json.dumps(info, indent=2) + "\n")
    if status["status"] != "done":
        print(
            f"Source snapshot is {status['status']}: {status.get('progress_message') or 'archive preparation pending'}"
        )
        print("Rerun this command after Software Heritage finishes preparing the archive.")
        return 75 if status["status"] in {"new", "pending"} else 1
    directory = REFERENCES / ".downloads"
    directory.mkdir(parents=True, exist_ok=True)
    destination = directory / ("openbis-7.0.0-source-" + info["directory"] + ".tar.gz")
    sha256 = hashlib.sha256()
    if destination.exists():
        with destination.open("rb") as source:
            while chunk := source.read(4 * 1024 * 1024):
                sha256.update(chunk)
        if sha256.hexdigest() != info.get("archive_sha256"):
            raise ValueError("Existing archive has an unexpected digest; file preserved")
    else:
        partial = directory / (destination.name + ".part")
        with urlopen(status["fetch_url"], timeout=60) as response, partial.open("wb") as output:
            while chunk := response.read(4 * 1024 * 1024):
                output.write(chunk)
                sha256.update(chunk)
        partial.rename(destination)
    info.update(
        archive_path=str(destination.relative_to(ROOT)),
        archive_sha256=sha256.hexdigest(),
        verification="Archived revision/directory identities matched; local archive checksum recorded. Source-tree verification pending.",
    )
    info_path.write_text(json.dumps(info, indent=2) + "\n")
    print(destination)
    print("SHA-256:", sha256.hexdigest())
    extract_verified_source(destination, source_tree, info["directory"])
    info.update(
        source_tree_path=str(source_tree.relative_to(ROOT)),
        verified_tree=info["directory"],
        verification="Archive checksum and full extracted Git tree identity verified against the pinned revision/directory; no upstream code executed.",
    )
    info_path.write_text(json.dumps(info, indent=2) + "\n")
    print("Verified source tree:", source_tree)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, tarfile.TarError) as exc:
        print(f"Archived source download failed: {exc}", file=sys.stderr)
        sys.exit(1)
