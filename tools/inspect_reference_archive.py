#!/usr/bin/env python3
"""Inventory a checksum-pinned TAR/ZIP and safely publish selected reference files.

No upstream code executes. All input/output locations are explicit arguments. Selected
files are staged until the entire inventory succeeds; changed existing trees are preserved.
"""

import argparse
import fnmatch
import hashlib
import json
import stat
import sys
import tarfile
import tempfile
import warnings
import zipfile
from collections import Counter, defaultdict
from contextlib import contextmanager, nullcontext
from pathlib import Path, PurePosixPath

CHUNK_BYTES = 4 * 1024 * 1024


def sha256_file(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def safe_name(name):
    path = PurePosixPath(name)
    if (
        path.is_absolute()
        or ".." in path.parts
        or "\\" in name
        or "\x00" in name
        or (path.parts and path.parts[0].endswith(":"))
    ):
        raise ValueError(f"Unsafe archive member: {name!r}")
    return path


@contextmanager
def archive_members(path):
    """Yield metadata and streams without interpreting archived paths as host paths."""
    if zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as archive:
            aliases = defaultdict(list)
            for member in archive.infolist():
                aliases[member.header_offset].append(member)
            canonical = {}
            for offset, group in aliases.items():
                identities = {
                    (m.filename, m.CRC, m.file_size, m.compress_size, m.compress_type, m.flag_bits)
                    for m in group
                }
                if len(identities) != 1:
                    raise ValueError("Conflicting ZIP metadata for a shared local header")
                # IzPack's fat JAR repeats some central-directory references to the
                # same physical member. Use the reference with the real next boundary;
                # never change ZipInfo's bounds or disable overlap/CRC checking.
                canonical[offset] = max(group, key=lambda m: m._end_offset or 0)

            def entries():
                for member in archive.infolist():
                    mode = member.external_attr >> 16
                    kind = stat.S_IFMT(mode)
                    if kind not in (0, stat.S_IFREG, stat.S_IFDIR):
                        raise ValueError(f"Unsupported ZIP member type: {member.filename}")
                    if member.is_dir():
                        yield member.filename, 0, None
                    else:
                        with warnings.catch_warnings():
                            warnings.simplefilter("error", UserWarning)
                            with archive.open(canonical[member.header_offset]) as source:
                                yield member.filename, member.file_size, source

            yield "zip", entries()
    else:
        with tarfile.open(path, "r|*") as archive:

            def entries():
                for member in archive:
                    if member.isdir():
                        yield member.name, 0, None
                    elif member.isfile():
                        with archive.extractfile(member) as source:
                            yield member.name, member.size, source
                    else:
                        raise ValueError(f"Unsupported TAR member type: {member.name}")

            yield "tar", entries()


def tree_inventory(root):
    if root.is_symlink() or not root.is_dir():
        raise ValueError("Existing output is not an ordinary directory; path preserved")
    result = {}
    for path in root.rglob("*"):
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError("Existing output contains a special entry; path preserved")
        if path.is_file():
            result[path.relative_to(root).as_posix()] = sha256_file(path)
    return result


def inspect_archive(
    path, expected_sha256, destination=None, patterns=(), separate_duplicates=False
):
    path = Path(path)
    if sha256_file(path) != expected_sha256:
        raise ValueError(f"Archive checksum mismatch: {path}")
    if bool(destination) != bool(patterns):
        raise ValueError("Specify both an output directory and extraction patterns, or neither")
    destination = Path(destination) if destination is not None else None
    if destination is not None:
        destination.parent.mkdir(parents=True, exist_ok=True)
    staging_context = (
        tempfile.TemporaryDirectory(prefix=".reference-extract-", dir=destination.parent)
        if destination is not None
        else nullcontext(None)
    )
    report = {
        "archive": {"path": str(path), "bytes": path.stat().st_size, "sha256": expected_sha256},
        "entries": [],
        "extracted": [],
    }
    seen = Counter()
    matched = set()
    suffixes = Counter()
    with staging_context as temporary:
        staging = Path(temporary) if temporary is not None else None
        with archive_members(path) as (kind, members):
            report["archive"]["format"] = kind
            for index, (name, declared_size, source) in enumerate(members):
                relative = safe_name(name)
                normalized = relative.as_posix()
                if normalized in seen and not separate_duplicates:
                    raise ValueError(f"Duplicate archive member: {name}")
                seen[normalized] += 1
                if source is None:
                    continue
                if normalized == ".":
                    raise ValueError(f"Unsafe empty file name: {name!r}")
                selected = [pattern for pattern in patterns if fnmatch.fnmatchcase(name, pattern)]
                extracted_name = (
                    PurePosixPath("entries", f"{index:06d}") / relative
                    if separate_duplicates
                    else relative
                )
                output_path = staging / extracted_name if staging is not None and selected else None
                if output_path is not None:
                    output_path.parent.mkdir(parents=True, exist_ok=True)
                output_context = output_path.open("xb") if output_path else nullcontext(None)
                digest = hashlib.sha256()
                size = 0
                with output_context as output:
                    while chunk := source.read(CHUNK_BYTES):
                        digest.update(chunk)
                        size += len(chunk)
                        if output is not None:
                            output.write(chunk)
                if size != declared_size:
                    raise ValueError(f"Truncated archive member: {name}")
                report["entries"].append(
                    {"index": index, "name": name, "bytes": size, "sha256": digest.hexdigest()}
                )
                suffixes[relative.suffix or "(none)"] += 1
                if selected:
                    matched.update(selected)
                    report["extracted"].append(extracted_name.as_posix())
        missing = set(patterns) - matched
        if missing:
            raise ValueError(f"Extraction patterns matched no files: {sorted(missing)}")
        if staging is not None:
            if destination.exists() or destination.is_symlink():
                if tree_inventory(destination) != tree_inventory(staging):
                    raise ValueError("Existing extracted files differ; local files preserved")
            else:
                staging.rename(destination)
        report["file_count"] = len(report["entries"])
        report["suffix_counts"] = dict(sorted(suffixes.items()))
        report["duplicate_names"] = {name: count for name, count in seen.items() if count > 1}
        report["extraction_root"] = str(destination) if destination is not None else None
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--sha256", required=True, help="Expected SHA-256 from the parent manifest")
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--extract", action="append", default=[], help="Member glob, repeatable")
    parser.add_argument(
        "--separate-duplicates",
        action="store_true",
        help="Retain each entry in an indexed directory",
    )
    args = parser.parse_args()
    try:
        report = inspect_archive(
            args.archive, args.sha256, args.output, args.extract, args.separate_duplicates
        )
        args.report.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=args.report.parent, delete=False) as output:
            json.dump(report, output, indent=2)
            output.write("\n")
            temporary = Path(output.name)
        temporary.replace(args.report)
    except (OSError, ValueError, tarfile.TarError, zipfile.BadZipFile, UserWarning) as error:
        print(f"Reference inspection failed: {error}", file=sys.stderr)
        return 1
    print(
        f"Verified {report['file_count']} members; extracted {len(report['extracted'])}; report: {args.report}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
