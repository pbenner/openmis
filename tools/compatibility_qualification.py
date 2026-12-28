"""Archive a complete native story run and issue only its verified core scope."""

import argparse
import json
import re
import shutil
from collections import Counter
from pathlib import Path

from native_fixture import digest, write_json

REQUIRED = {
    "read-only-inventory": 1,
    "nullable-array-history": 1,
    "native-record-mutations": 1,
    "bidirectional-record-roundtrip": 1,
    "authorization-matrix": 1,
    "handover-writer-exclusion": 2,
    **{
        "handover-interrupted-" + p: 2
        for p in ("admission-stopped", "database-fenced", "storage-fenced", "before-enable")
    },
    **{
        "handover-blocked-" + b: 1
        for b in (
            "prepared-transaction",
            "filesystem-journal",
            "message-queue",
            "file-transfer",
            "unknown-mutator",
            "sql-fence-failed",
            "filesystem-fence-failed",
        )
    },
    **{
        "unsupported-" + b: 1
        for b in (
            "release-artifact",
            "runtime",
            "schema-version",
            "extra-native-object",
            "storage-identity",
            "known-source-contradiction",
            "unimplemented-behavior",
            "residual-materials",
        )
    },
}


def story(case):
    if case.startswith("handover-interrupted-") or case.startswith("handover-blocked-"):
        return "US1-C14"
    if case.startswith("unsupported-"):
        return "US1-C16"
    return {
        "read-only-inventory": "US1-C01",
        "nullable-array-history": "US1-C01",
        "bidirectional-record-roundtrip": "US1-C02",
        "native-record-mutations": "US1-C03",
        "authorization-matrix": "US1-C04",
        "handover-writer-exclusion": "US1-C15",
    }[case]


def validate(log, profile, patch, profile_path, patch_path):
    if not re.search(
        r"test result: ok\. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;", log
    ):
        raise ValueError("All nine registered native story tests must pass in one run")
    paths = [Path(p) for p in re.findall(r"Native compatibility evidence: ([^\r\n]+)", log)]
    if len(paths) != sum(REQUIRED.values()) or len(set(paths)) != len(paths):
        raise ValueError("Native story evidence is missing or duplicated")
    cases, binaries, directions = [], set(), {}
    for path in paths:
        if not path.is_absolute() or path.is_symlink() or path.stat().st_size > 16_777_216:
            raise ValueError("A bounded original native case artifact is required")
        case = json.loads(path.read_text())
        source = path.with_suffix(".sources")
        if digest(source / "profile.json") != digest(profile_path) or digest(
            source / "patch.json"
        ) != digest(patch_path):
            raise ValueError("The tested source profile or patch identity changed")
        if (
            case.get("format") != "openmis.native-compatibility-evidence/1"
            or case.get("case_passed") is not True
            or case.get("fixture_only") is not True
            or case.get("compatibility_certified") is not False
            or case.get("adapter_revision") != profile["adapter_revision"]
            or case.get("release_bundle_sha256") != profile["artifacts"]["bundle_sha256"]
            or case.get("before", {}).get("schema") != case.get("after", {}).get("schema")
            or not case.get("before", {}).get("schema")
        ):
            raise ValueError("Native case identity, outcome or schema preservation differs")
        reference = case.get("reference_before", case.get("reference", {}))
        if reference.get("server_sha256") != patch["patched_server_sha256"]:
            raise ValueError("A native case used the wrong server library")
        binaries.add(case["worker_sha256"])
        if not re.fullmatch(r"[0-9a-f]{64}", case["worker_sha256"]):
            raise ValueError("Missing compiled-worker digest")
        if case["case"].startswith(("handover-interrupted-", "handover-writer-exclusion")):
            directions.setdefault(case["case"], set()).add(case.get("owner_after"))
        cases.append((path, case))
    if Counter(c["case"] for _, c in cases) != Counter(REQUIRED) or len(binaries) != 1:
        raise ValueError("The complete case matrix must use one compiled worker")
    if any(v != {"legacy", "openmis"} for v in directions.values()):
        raise ValueError("Both handover directions must have passed")
    return cases


def publish(args):
    if args.output.exists() or not args.output.is_absolute():
        raise ValueError("Qualification output must be a fresh absolute directory")
    profile, patch = (
        json.loads(args.profile.read_text()),
        json.loads(args.patch_manifest.read_text()),
    )
    if profile["acceptance"]:
        raise ValueError("Qualification must start from the tested empty candidate")
    cases = validate(args.log.read_text(), profile, patch, args.profile, args.patch_manifest)
    args.output.mkdir(mode=0o700)
    shutil.copy2(args.log, args.output / "native-tests.log")
    shutil.copy2(args.profile, args.output / "candidate-profile.json")
    shutil.copy2(args.patch_manifest, args.output / "patch-manifest.json")
    receipts = {}
    for index, (path, case) in enumerate(cases):
        root = args.output / f"case-{index + 1:02}-{case['case']}"
        shutil.copytree(path.parent, root, symlinks=False)
        entries = []
        for artifact in sorted(root.rglob("*")):
            if artifact.is_file():
                entries.append(
                    {
                        "path": str(artifact.relative_to(args.output)),
                        "sha256": digest(artifact),
                        "bytes": artifact.stat().st_size,
                    }
                )
        inventory = root / "artifact-inventory.json"
        write_json(inventory, entries)
        receipts.setdefault(story(case["case"]), []).append(
            {
                "case": case["case"],
                "run_id": case["run_id"],
                "path": str((root / path.name).relative_to(args.output)),
                "sha256": digest(root / path.name),
                "inventory_sha256": digest(inventory),
                "worker_sha256": case["worker_sha256"],
            }
        )
    for name, entries in receipts.items():
        artifact = args.output / (name + ".json")
        write_json(
            artifact,
            {
                "format": "openmis.us1-scoped-evidence/1",
                "case": name,
                "passed": True,
                "scope": "native.records",
                "evidence": entries,
            },
        )
        profile["acceptance"][name] = {
            "passed": True,
            "artifact_sha256": digest(artifact),
            "adapter_revision": profile["adapter_revision"],
            "bundle_sha256": profile["artifacts"]["bundle_sha256"],
            "schema_revision": profile["schema_revision"],
        }
    profile.update(
        id=patch["patch_id"] + "-us1-core-records",
        qualification_scope="core_records",
        required_acceptance=sorted(receipts),
        certified_capabilities=["native.records"],
    )
    write_json(args.output / "core-records-profile.json", profile)
    write_json(
        args.output / "summary.json",
        {
            "format": "openmis.us1-qualification/1",
            "task": "T054",
            "story_tests_passed": 9,
            "native_case_executions": len(cases),
            "qualification_scope": "core_records",
            "certified_capabilities": ["native.records"],
            "adapter_revision": profile["adapter_revision"],
            "worker_sha256": cases[0][1]["worker_sha256"],
            "full_compatibility_certified": False,
            "profile_sha256": digest(args.output / "core-records-profile.json"),
            "scope_exclusions": [
                "Metadata mutation/governance/process commands",
                "File writes and complete recovery acceptance",
                "Browser and Linux desktop workflows",
                "Complete Python and Rust SDKs",
                "Full C01–C16 product qualification",
            ],
        },
    )
    print("Archived measured US1 receipts; issued native.records scope only.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("log", "profile", "patch-manifest", "output"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        publish(args)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"Qualification refused: {error}\n")


if __name__ == "__main__":
    main()
