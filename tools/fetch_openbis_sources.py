#!/usr/bin/env python3
"""Fetch and verify the pinned openBIS references without modifying existing work."""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parents[1]
REFERENCES = ROOT / "references" / "openbis"


class FetchError(Exception):
    """The reference could not be fetched or verified."""


def git(directory, *arguments, timeout=900):
    """Bound the whole Git process group, including HTTP helper processes."""
    command = ["git", "-C", str(directory), *arguments]
    process = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env={**os.environ, "GIT_TERMINAL_PROMPT": "0"},
        start_new_session=True,
    )
    try:
        output, error = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        process.communicate()
        raise FetchError(f"Git exceeded {timeout}s: {' '.join(arguments[:3])}") from exc
    if process.returncode:
        raise FetchError(error.strip()[-4000:] or f"Git exited {process.returncode}")
    return output.strip()


def verify(directory, release, repository):
    actual = git(directory, "rev-parse", "HEAD")
    if actual != release["commit"]:
        raise FetchError(
            f"Expected {release['commit']}, found {actual}; preserved existing checkout"
        )
    if git(directory, "remote", "get-url", "origin") != repository:
        raise FetchError("Unexpected origin; preserved existing checkout")
    if git(directory, "status", "--porcelain", "--untracked-files=all"):
        raise FetchError("Checkout contains local changes; preserved existing checkout")
    git(directory, "fsck", "--connectivity-only", "--no-reflogs")
    files = git(directory, "ls-tree", "-r", "--name-only", "HEAD").splitlines()
    if not files:
        raise FetchError("The source tree is empty")
    return {"state": "verified", "commit": actual, "tracked_files": len(files)}


def fetch_release(references, release, repository, timeout):
    destination = references / release["version"]
    if destination.exists():
        return verify(destination, release, repository)
    staging = references / ".pending" / release["version"]
    staging.mkdir(parents=True, exist_ok=True)
    if not (staging / ".git").exists():
        if any(staging.iterdir()):
            raise FetchError(f"Nonempty staging directory is not a Git checkout: {staging}")
        git(staging, "init", "--quiet")
        git(staging, "remote", "add", "origin", repository)
    elif git(staging, "remote", "get-url", "origin") != repository:
        raise FetchError("Unexpected staging origin; preserved staging directory")
    if git(staging, "status", "--porcelain", "--untracked-files=all"):
        raise FetchError("Staging contains local changes; preserved staging directory")
    git(
        staging,
        "fetch",
        "--quiet",
        "--depth",
        "1",
        "--no-tags",
        "origin",
        f"refs/tags/{release['version']}",
        timeout=timeout,
    )
    actual = git(staging, "rev-parse", "FETCH_HEAD^{commit}")
    if actual != release["commit"]:
        raise FetchError(
            f"Tag resolved to {actual}, expected {release['commit']}; refusing checkout"
        )
    git(staging, "-c", "advice.detachedHead=false", "checkout", "--quiet", "--detach", actual)
    result = verify(staging, release, repository)
    staging.rename(destination)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--verify-only", action="store_true", help="Check local sources without network access"
    )
    parser.add_argument(
        "--timeout", type=int, default=900, help="Maximum seconds for each Git fetch (default: 900)"
    )
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    manifest = json.loads((REFERENCES / "sources.lock.json").read_text())
    repository = manifest["repository"]
    releases = manifest["releases"]
    for release in releases:
        if not re.fullmatch(r"\d+\.\d+\.\d+", release["version"]):
            raise FetchError("Invalid release version in source manifest")
        if not re.fullmatch(r"[0-9a-f]{40}", release["commit"]):
            raise FetchError("Invalid source commit in manifest")
    network_error = None
    if not args.verify_only and any(not (REFERENCES / r["version"]).exists() for r in releases):
        print("Checking official source host connectivity...", flush=True)
        try:
            with urlopen(repository + "/info/refs?service=git-upload-pack", timeout=15):
                pass
        except (OSError, ValueError) as exc:
            network_error = str(exc)
    report = {
        "checked_at": datetime.now(UTC).isoformat(),
        "repository": repository,
        "releases": [],
        "runtime": {
            "state": "not_checked",
            "available_tools": {
                name: shutil.which(name) is not None
                for name in ["java", "psql", "docker", "podman"]
            },
        },
    }
    for release in releases:
        destination = REFERENCES / release["version"]
        entry = {**release, "path": str(destination.relative_to(ROOT))}
        print(f"openBIS {release['version']}: ", end="", flush=True)
        try:
            if destination.exists():
                entry.update(verify(destination, release, repository))
            elif args.verify_only:
                raise FetchError("Source checkout is missing")
            elif network_error:
                raise FetchError(f"Source host unavailable: {network_error}")
            else:
                entry.update(fetch_release(REFERENCES, release, repository, args.timeout))
            print(f"verified {entry['commit']}")
        except (FetchError, OSError) as exc:
            entry.update(state="unavailable", error=str(exc))
            print(entry["error"])
        report["releases"].append(entry)
    status = REFERENCES / "status.json"
    temporary = REFERENCES / "status.json.tmp"
    temporary.write_text(json.dumps(report, indent=2) + "\n")
    temporary.replace(status)
    return 0 if all(entry["state"] == "verified" for entry in report["releases"]) else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (FetchError, OSError, ValueError) as exc:
        print(f"Reference setup failed: {exc}", file=sys.stderr)
        sys.exit(1)
