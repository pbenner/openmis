"""Build and test an explicit local derivative of the pinned openBIS 7.0.0 AS JAR.

The upstream archive and JAR are inputs only. The method donor is not a replacement
class: one compiled method is merged into the original class using bundled ASM.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ORIGINAL_SHA256 = "a44883f0dc2fb8805c4b5816eae4948ea4826c91ce61314733a5eac54c591e5c"
CLASS = "ch/systemsx/cisd/openbis/generic/server/business/bo/common/HistoryPropertyRecordDataObjectBinding.class"
PATCH_ID = "openbis-7.0.0-openmis-null-array-history-1"


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build(args):
    for name in ("original", "libraries", "jdk", "patch_directory", "output"):
        path = getattr(args, name)
        if not path.is_absolute():
            raise ValueError(f"An explicit absolute {name} path is required")
    if args.output.exists() or sha256(args.original) != ORIGINAL_SHA256:
        raise ValueError("Output must be fresh and original must match the pinned upstream JAR")
    with zipfile.ZipFile(args.original) as archive:
        names = archive.namelist()
        if len(set(names)) != len(names) or CLASS not in names:
            raise ValueError("Invalid upstream JAR inventory")
        if any(
            n.startswith("META-INF/") and n.upper().endswith((".SF", ".RSA", ".DSA", ".EC"))
            for n in names
        ):
            raise ValueError("Refusing to invalidate a signed upstream JAR")
        original_class = archive.read(CLASS)
    args.output.mkdir(mode=0o700)
    original_snapshot = args.output / "upstream-original.jar"
    shutil.copyfile(args.original, original_snapshot)
    classes = args.output / "build-tools"
    donor = args.output / "method-donor"
    tests = args.output / "regression"
    for path in (classes, donor, tests):
        path.mkdir()
    java, javac = args.jdk / "bin/java", args.jdk / "bin/javac"
    logs = []

    def run(label, command, *, expected=0):
        result = subprocess.run(command, capture_output=True, text=True, check=False)
        (args.output / (label + ".log")).write_text(result.stdout + result.stderr)
        logs.append(label + ".log")
        if result.returncode != expected:
            raise ValueError(f"Patch build step failed: {label}; retained its diagnostic log")
        return result.stdout + result.stderr

    version = run("compiler-version", [str(javac), "-version"])
    if not version.startswith("javac 21."):
        raise ValueError("This pinned patch requires a Java 21 compiler")
    run("runtime-version", [str(java), "-version"])
    sources = {
        name: args.patch_directory / (name + ".java")
        for name in (
            "PatchHistoryArrays",
            "HistoryPropertyRecordDataObjectBinding",
            "HistoryArrayRegression",
        )
    }
    # Keep compiler plugins disabled; bundled libraries are class-path inputs only.
    common = [str(javac), "-proc:none", "--release", "21"]
    classpath = str(args.libraries / "*")
    run(
        "compile-patcher",
        [*common, "-cp", classpath, "-d", str(classes), str(sources["PatchHistoryArrays"])],
    )
    run(
        "compile-donor",
        [*common, "-d", str(donor), str(sources["HistoryPropertyRecordDataObjectBinding"])],
    )
    run(
        "compile-regression",
        [*common, "-cp", classpath, "-d", str(tests), str(sources["HistoryArrayRegression"])],
    )
    regression_cp = os.pathsep.join((str(tests), str(args.original), classpath))
    red = run(
        "original-regression",
        [str(java), "-cp", regression_cp, "HistoryArrayRegression"],
        expected=1,
    )
    if "RESULT passed=10 failed=8" not in red:
        raise ValueError("The upstream artifact does not reproduce the expected regression")
    original_path = args.output / "original.class"
    original_path.write_bytes(original_class)
    patched_class = args.output / "patched.class"
    run(
        "patch",
        [
            str(java),
            "-cp",
            os.pathsep.join((str(classes), classpath)),
            "PatchHistoryArrays",
            str(original_path),
            str(donor / CLASS),
            str(patched_class),
        ],
    )
    output = args.output / args.original.name
    with zipfile.ZipFile(args.original) as old, zipfile.ZipFile(output, "x") as new:
        new.comment = old.comment
        for member in old.infolist():
            new.writestr(
                member, patched_class.read_bytes() if member.filename == CLASS else old.read(member)
            )
    with zipfile.ZipFile(args.original) as old, zipfile.ZipFile(output) as new:
        if old.namelist() != new.namelist():
            raise ValueError("The patch changed the JAR entry inventory")
        changed = [name for name in old.namelist() if old.read(name) != new.read(name)]
        if changed != [CLASS]:
            raise ValueError("The patch changed unexpected JAR entries")
    green = run(
        "patched-regression",
        [
            str(java),
            "-cp",
            os.pathsep.join((str(tests), str(output), classpath)),
            "HistoryArrayRegression",
        ],
    )
    if "RESULT passed=18 failed=0" not in green:
        raise ValueError("The patched regression did not complete")
    manifest = {
        "format": "openmis.local-openbis-patch/1",
        "patch_id": PATCH_ID,
        "upstream_release": "7.0.0",
        "upstream_build": "7.0.0:1782999440:clean",
        "source_commit": None,
        "upstream_artifact_modified": False,
        "original": {
            "path": str(args.original),
            "sha256": ORIGINAL_SHA256,
            "snapshot": str(original_snapshot),
        },
        "patched": {"path": str(output), "sha256": sha256(output)},
        "changed_entries": changed,
        "changed_method": "convertToArray",
        "compiler": version.strip(),
        "regression": {
            "original_passed": 10,
            "original_failed": 8,
            "patched_passed": 18,
            "patched_failed": 0,
        },
        "sources": {
            str(path): sha256(path) for path in [Path(__file__).resolve(), *sources.values()]
        },
        "asm_inputs": {path.name: sha256(path) for path in sorted(args.libraries.glob("asm*.jar"))},
        "logs": {name: sha256(args.output / name) for name in logs},
        "native_api_verification": "pending",
        "compatibility_certified": False,
    }
    (args.output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(
        "Patched one class entry; original regression reproduced and all 18 patched binding checks passed."
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("original", "libraries", "jdk", "patch-directory", "output"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        build(args)
    except (OSError, ValueError, zipfile.BadZipFile) as error:
        parser.exit(1, f"Patch build stopped: {error}\n")


if __name__ == "__main__":
    main()
