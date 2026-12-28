#!/usr/bin/env python3
"""Download checksum-pinned openBIS release bundles from the working release mirror."""

import hashlib
import json
import subprocess
import sys
import tarfile
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
REFERENCES = ROOT / "references" / "openbis"


def verify_bundle(path, expected):
    md5 = hashlib.md5()
    sha256 = hashlib.sha256()
    size = 0
    with path.open("rb") as source:
        while chunk := source.read(4 * 1024 * 1024):
            md5.update(chunk)
            sha256.update(chunk)
            size += len(chunk)
    if md5.hexdigest() != expected["published_md5"]:
        raise ValueError(f"Publisher checksum mismatch: {path.name}")
    if expected.get("sha256") and sha256.hexdigest() != expected["sha256"]:
        raise ValueError(f"Pinned SHA-256 mismatch: {path.name}")
    return {"bytes": size, "md5": md5.hexdigest(), "sha256": sha256.hexdigest()}


def fetch_bundle(directory, expected):
    directory.mkdir(parents=True, exist_ok=True)
    filename = Path(urlsplit(expected["url"]).path).name
    if not filename.endswith(".tar.gz"):
        raise ValueError("Expected a release tar.gz URL")
    destination = directory / filename
    if destination.exists():
        return destination, verify_bundle(destination, expected)
    partial = directory / (filename + ".part")
    subprocess.run(
        [
            "curl",
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "15",
            "--max-time",
            "1200",
            "--retry",
            "2",
            "--retry-max-time",
            "1200",
            "--continue-at",
            "-",
            "--output",
            str(partial),
            expected["url"],
        ],
        check=True,
        timeout=1300,
    )
    result = verify_bundle(partial, expected)
    partial.rename(destination)
    return destination, result


def inspect_bundle(path):
    """List contents without extracting files or executing upstream code."""
    with tarfile.open(path, "r|gz") as archive:
        return [
            {"name": member.name, "bytes": member.size} for member in archive if member.isfile()
        ]


def main():
    manifest = json.loads((REFERENCES / "sources.lock.json").read_text())
    report = {
        "notice": "Release checksums verify downloaded artifacts. Source commit identity and runtime compatibility require separate checks.",
        "releases": [],
    }
    for release in manifest["releases"]:
        print(f"openBIS {release['version']}: downloading/verifying release bundle", flush=True)
        entry = {"version": release["version"], "url": release["release_bundle"]["url"]}
        try:
            path, checksums = fetch_bundle(REFERENCES / ".downloads", release["release_bundle"])
            entry.update(checksums)
            entry.update(
                state="checksum_verified",
                path=str(path.relative_to(ROOT)),
                contents=inspect_bundle(path),
            )
            print(
                f"  {entry['bytes']} bytes; {len(entry['contents'])} files; SHA-256 {entry['sha256']}",
                flush=True,
            )
        except (OSError, ValueError, tarfile.TarError, subprocess.SubprocessError) as exc:
            entry.update(state="unavailable", error=str(exc))
            print(f"  {exc}", file=sys.stderr, flush=True)
        report["releases"].append(entry)
    temporary = REFERENCES / "release-bundles.status.json.tmp"
    temporary.write_text(json.dumps(report, indent=2) + "\n")
    temporary.replace(REFERENCES / "release-bundles.status.json")
    return 0 if all(r["state"] == "checksum_verified" for r in report["releases"]) else 1


if __name__ == "__main__":
    sys.exit(main())
