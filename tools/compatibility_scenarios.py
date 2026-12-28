"""Public native compatibility scenarios, with fresh evidence and explicit bindings."""

import argparse
import json
import os
import re
import subprocess
import uuid
from pathlib import Path

from compatibility_authorization import run as authorization_case
from compatibility_bidirectional import run as bidirectional_case
from compatibility_evidence import coverage, read_comparisons
from compatibility_fixture import CycleFixture, private
from compatibility_handover_case import run as handover_case
from compatibility_inspection import inspect
from compatibility_mutation_case import run as mutation_case
from compatibility_negative import CASES as NEGATIVE_CASES
from compatibility_negative import run as negative_assessment
from compatibility_nullable import run as nullable_arrays
from compatibility_oracle import capture
from compatibility_preservation import snapshot
from compatibility_reference import authorization_policy, verify_installed_reference
from native_fixture import digest, load_config, write_json


def load(path):
    if (
        not path.is_absolute()
        or path.is_symlink()
        or not path.is_file()
        or path.stat().st_size > 16_777_216
    ):
        raise ValueError("An absolute bounded regular input file is required")
    return json.loads(path.read_text())


def connections(value, base):
    """Resolve private endpoint files at the settings boundary, before relocation."""
    if isinstance(value, dict):
        return {
            key: str((base / child).resolve()) if key == "url_file" else connections(child, base)
            for key, child in value.items()
        }
    if isinstance(value, list):
        return [connections(child, base) for child in value]
    return value


def worker(executable, settings, root, name, action):
    output = root / (name + ".json")
    config = root / (name + "-settings.json")
    settings = dict(settings, output=str(output))
    private(config, json.dumps(settings, indent=2) + "\n")
    subprocess.run(
        [str(executable), "compatibility-worker", "--settings", str(config), "--action", action],
        check=True,
        timeout=180,
    )
    return load(output)


def run(args):
    if (
        args.case
        in ("nullable-array-history", "native-record-mutations", "bidirectional-record-roundtrip")
        and not args.allow_native_probes
    ):
        raise ValueError("Nullable array probes require explicit fixture mutation mode")
    negative = (
        args.case.removeprefix("unsupported-") if args.case.startswith("unsupported-") else None
    )
    if (
        args.case
        not in (
            "read-only-inventory",
            "nullable-array-history",
            "native-record-mutations",
            "bidirectional-record-roundtrip",
            "authorization-matrix",
        )
        and negative not in NEGATIVE_CASES
        and not args.case.startswith("handover-")
    ):
        raise ValueError(f"Native scenario executor is not implemented: {args.case}")
    if not args.report.is_absolute() or args.report.exists() or args.report.is_symlink():
        raise ValueError("Select a fresh absolute report path")
    run_id = os.environ.get("OPENMIS_COMPATIBILITY_RUN_ID", "compatibility-" + uuid.uuid4().hex)
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,160}", run_id):
        raise ValueError("Invalid compatibility run identity")
    settings = load(args.settings)
    if (
        set(settings) - {"probe_placement", "cycles"}
        != {"format", "fixture_config", "read_worker_settings", "databases"}
        or settings["format"] != "openmis.compatibility-scenarios/1"
    ):
        raise ValueError("Invalid native scenario settings")
    if Path(settings["fixture_config"]).resolve() != args.config.resolve():
        raise ValueError("Scenario settings refer to a different fixture")
    reference = CycleFixture(load_config(args.config))
    preparation = load(reference.root / "preparation.json")
    if (
        preparation.get("database_copy") != "physical-basebackup"
        or preparation.get("installation") != reference.prefix
    ):
        raise ValueError("Native scenarios require an isolated physical-copy fixture")
    selected, patch = load(args.profile), load(args.patch_manifest)
    identity = verify_installed_reference(reference, selected, patch)
    authorization = authorization_policy(reference)
    manifest = load(args.manifest)
    if (
        manifest.get("seed_state") != "complete"
        or manifest["release_bundle_sha256"] != identity["release_bundle_sha256"]
    ):
        raise ValueError("The complete seeded reference manifest is required")
    seed = (args.manifest.parent / manifest["seed_observations"]).resolve()
    if digest(seed) != manifest["evidence_sha256"]["seed-progress.json"]:
        raise ValueError("Frozen native seed evidence differs")
    source_settings = Path(settings["read_worker_settings"])
    read_settings = connections(load(source_settings), source_settings.parent)
    read_settings["project_level_authorization"] = authorization["project_level_authorization"]
    if read_settings["installation"] != reference.prefix or read_settings.get("mutation"):
        raise ValueError("The read worker must bind this fixture without mutation settings")
    bindings = connections(settings["databases"], args.settings.parent)
    if set(bindings) != {"main", "messages", "pathinfo"}:
        raise ValueError("All three native participant bindings are required")
    evidence = args.report.with_suffix(".evidence")
    evidence.mkdir(mode=0o700)
    queries = load(args.catalog_queries)
    write_json(evidence / "reference-before.json", identity)
    executable_digest = digest(args.worker)
    preserve = {
        "role": bindings["main"]["connection"]["role"],
        "socket": reference.mount + "/socket",
        "root": Path(read_settings["storage"]["committed_root"]),
    }
    if args.case.startswith("handover-") or args.case == "authorization-matrix":
        observed = inspect(reference, selected, bindings, read_settings, queries, identity)
        write_json(evidence / "inspection.json", observed)
        assessment = worker(
            args.worker,
            dict(
                read_settings,
                assessment={
                    "profile": str(args.profile),
                    "observation": str(evidence / "inspection.json"),
                    "databases": bindings,
                },
            ),
            evidence,
            "candidate-assessment",
            "assess",
        )
        assessed = assessment["assessment"]
        if assessed["state"] != "incomplete" or any(
            issue["category"] != "acceptance-evidence" for issue in assessed["issues"]
        ):
            raise ValueError("The compiled adapter does not match the candidate fixture")
        observed = assessment["observation"]
        write_json(evidence / "compiled-inspection.json", observed)
    if args.case.startswith("handover-"):
        if not args.allow_native_probes or args.to not in ("openmis", "legacy"):
            raise ValueError("An explicit fixture handover direction is required")
        result = handover_case(
            args.case,
            args.to,
            reference,
            settings.get("cycles"),
            args.worker,
            args.profile,
            evidence / "compiled-inspection.json",
            evidence,
            lambda: snapshot(reference, queries, **preserve),
        )
        after_identity = verify_installed_reference(reference, selected, patch)
        if executable_digest != digest(args.worker):
            raise ValueError("The handover worker changed during the scenario")
        write_json(
            args.report,
            {
                "format": "openmis.native-compatibility-evidence/1",
                "case": args.case,
                "run_id": run_id,
                "fixture_only": True,
                "case_passed": True,
                "compatibility_certified": False,
                "reference_release": "7.0.0",
                "release_bundle_sha256": identity["release_bundle_sha256"],
                "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
                "reference_before": identity,
                "reference_after": after_identity,
                "adapter_revision": observed["adapter_revision"],
                "worker_sha256": executable_digest,
                **result,
            },
        )
        print("Physical fixture handover verified; production qualification remains separate.")
        return
    if args.case == "authorization-matrix":
        result = authorization_case(
            reference,
            settings.get("cycles"),
            args.worker,
            args.profile,
            evidence / "compiled-inspection.json",
            evidence,
            read_settings,
            lambda settings, root, name, action: worker(args.worker, settings, root, name, action),
            lambda: snapshot(reference, queries, **preserve),
        )
        after_identity = verify_installed_reference(reference, selected, patch)
        if executable_digest != digest(args.worker):
            raise ValueError("The authorization worker changed during the scenario")
        write_json(
            args.report,
            {
                "format": "openmis.native-compatibility-evidence/1",
                "case": args.case,
                "run_id": run_id,
                "fixture_only": True,
                "case_passed": True,
                "compatibility_certified": False,
                "reference_release": "7.0.0",
                "release_bundle_sha256": identity["release_bundle_sha256"],
                "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
                "reference_before": identity,
                "reference_after": after_identity,
                "worker_sha256": executable_digest,
                **result,
            },
        )
        print("Native authorization and denied effects match; no qualification issued.")
        return
    if args.case in ("native-record-mutations", "bidirectional-record-roundtrip"):
        before = snapshot(reference, queries, **preserve)
        observed = inspect(reference, selected, bindings, read_settings, queries, identity)
        write_json(evidence / "inspection.json", observed)
        executor = mutation_case if args.case == "native-record-mutations" else bidirectional_case
        result = executor(
            reference,
            settings.get("cycles"),
            args.worker,
            args.profile,
            evidence / "inspection.json",
            evidence,
            lambda root, name: worker(args.worker, read_settings, root, name, "snapshot"),
        )
        after = snapshot(reference, queries, **preserve)
        before["untouched_records"] = result.pop("before_untouched")
        after["untouched_records"] = result.pop("after_untouched")
        after_identity = verify_installed_reference(reference, selected, patch)
        if (
            before["schema"] != after["schema"]
            or before["files"] != after["files"]
            or executable_digest != digest(args.worker)
        ):
            raise ValueError("Record mutations changed a protected fixture resource")
        write_json(
            args.report,
            {
                "format": "openmis.native-compatibility-evidence/1",
                "case": args.case,
                "run_id": run_id,
                "fixture_only": True,
                "case_passed": True,
                "compatibility_certified": False,
                "reference_release": "7.0.0",
                "release_bundle_sha256": identity["release_bundle_sha256"],
                "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
                "before": before,
                "after": after,
                "reference_before": identity,
                "reference_after": after_identity,
                "worker_sha256": executable_digest,
                **result,
            },
        )
        print(
            "Durable record mutations match native Java reads and history; no qualification issued."
        )
        return
    if negative:
        before = snapshot(reference, queries, **preserve)
        observed = inspect(reference, selected, bindings, read_settings, queries, identity)
        write_json(evidence / "inspection.json", observed)
        result = negative_assessment(
            negative,
            reference,
            selected,
            observed,
            bindings,
            read_settings,
            queries,
            evidence,
            lambda settings, root, name, action: worker(args.worker, settings, root, name, action),
        )
        after = snapshot(reference, queries, **preserve)
        if (
            before != after
            or identity != verify_installed_reference(reference, selected, patch)
            or executable_digest != digest(args.worker)
            or authorization != authorization_policy(reference)
        ):
            raise ValueError("Negative assessment changed the original native installation")
        write_json(
            args.report,
            {
                "format": "openmis.native-compatibility-evidence/1",
                "case": args.case,
                "run_id": run_id,
                "fixture_only": True,
                "case_passed": True,
                "compatibility_certified": False,
                "reference_release": "7.0.0",
                "release_bundle_sha256": identity["release_bundle_sha256"],
                "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
                "before": before,
                "after": after,
                "reference": identity,
                "worker_sha256": executable_digest,
                **result,
            },
        )
        print("Unsupported installation rejected and preserved; no qualification issued.")
        return
    if args.case == "nullable-array-history":
        before = snapshot(reference, queries, **preserve)
        write_json(evidence / "before.json", before)
        results = nullable_arrays(
            reference,
            settings.get("probe_placement"),
            evidence,
            lambda root, name: worker(args.worker, read_settings, root, name, "snapshot"),
        )
        after_identity = verify_installed_reference(reference, selected, patch)
        after = snapshot(reference, queries, **preserve)
        write_json(evidence / "after.json", after)
        if (
            identity != after_identity
            or executable_digest != digest(args.worker)
            or authorization != authorization_policy(reference)
        ):
            raise ValueError("Native reference changed during nullable array probes")
        if before["schema"] != after["schema"]:
            raise ValueError("Native array probe changed the schema")
        write_json(
            args.report,
            {
                "format": "openmis.native-compatibility-evidence/1",
                "case": args.case,
                "run_id": run_id,
                "fixture_only": True,
                "case_passed": True,
                "compatibility_certified": False,
                "reference_release": "7.0.0",
                "release_bundle_sha256": identity["release_bundle_sha256"],
                "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
                "adapter_revision": results["ARRAY_STRING"]["initial_differential"][
                    "adapter_revision"
                ],
                "before": before,
                "after": after,
                "reference": identity,
                "profile_sha256": digest(args.profile),
                "patch_manifest_sha256": digest(args.patch_manifest),
                "worker_sha256": digest(args.worker),
                "arrays": results,
            },
        )
        print(
            "Four nullable array kinds match native current values and history; no qualification issued."
        )
        return
    # Native API downloads may maintain access timestamps. Their observation is
    # preparation; the preservation window encloses the Rust reads/assessment.
    capture(reference, evidence / "native", client_directory="client")
    before = snapshot(reference, queries, **preserve)
    write_json(evidence / "before.json", before)
    adapter = worker(args.worker, read_settings, evidence, "rust", "snapshot")
    native = load(evidence / "native/observation.json")
    comparisons = read_comparisons(native, adapter)
    write_json(evidence / "comparisons.json", comparisons)
    value_coverage = coverage(native, adapter, comparisons)
    observed = inspect(reference, selected, bindings, read_settings, queries, identity)
    write_json(evidence / "inspection.json", observed)
    assess_settings = dict(
        read_settings,
        assessment={
            "profile": str(args.profile),
            "observation": str(evidence / "inspection.json"),
            "databases": bindings,
        },
    )
    assessed = worker(args.worker, assess_settings, evidence, "assessment", "assess")
    # Two independent catalog collectors must agree before accepting this case.
    for label, database in observed["databases"].items():
        actual = assessed["observation"]["databases"][label]
        for field in ("catalog", "revision", "observed_cluster", "observed_database"):
            if actual[field] != database[field]:
                raise ValueError(f"Independent catalog collectors differ: {label}/{field}")
    after = snapshot(reference, queries, **preserve)
    write_json(evidence / "after.json", after)
    if before != after:
        raise ValueError("Read-only scenario changed native state; inspect before/after evidence")
    after_identity = verify_installed_reference(reference, selected, patch)
    write_json(evidence / "reference-after.json", after_identity)
    if (
        identity != after_identity
        or executable_digest != digest(args.worker)
        or authorization != authorization_policy(reference)
    ):
        raise ValueError("Native reference workers or libraries changed during the scenario")
    assessment = assessed["assessment"]
    if any(issue["category"] != "acceptance-evidence" for issue in assessment["issues"]):
        raise ValueError(
            "Native installation differs from its candidate profile; inspect assessment"
        )
    report = {
        "format": "openmis.native-compatibility-evidence/1",
        "case": args.case,
        "run_id": run_id,
        "reference_release": "7.0.0",
        "release_bundle_sha256": identity["release_bundle_sha256"],
        "fixture_only": True,
        "compatibility_certified": False,
        "case_passed": True,
        "qualification_exclusions": [
            "No production write admission or full compatibility qualification",
            "Other US1 scenarios and all later feature gates remain required",
        ],
        "oracle": {"origin": "native-as-dss-afs", "seed_sha256": digest(seed)},
        "adapter_revision": assessed["observation"]["adapter_revision"],
        "worker_sha256": digest(args.worker),
        "reference": identity,
        "authorization_configuration": authorization,
        "profile_sha256": digest(args.profile),
        "patch_manifest_sha256": digest(args.patch_manifest),
        "assessment": dict(assessment, status=assessment["state"]),
        "before": before,
        "after": after,
        "comparisons": comparisons,
        **value_coverage,
        "evidence": {
            p.relative_to(evidence).as_posix(): digest(p)
            for p in evidence.rglob("*")
            if p.is_file() and not p.name.endswith("-settings.json")
        },
    }
    write_json(args.report, report)
    print("Read-only native comparison passed; compatibility qualification remains incomplete.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--allow-native-probes", action="store_true")
    parser.add_argument("--case", required=True)
    parser.add_argument("--to", choices=("openmis", "legacy"))
    for name in (
        "config",
        "settings",
        "manifest",
        "profile",
        "patch-manifest",
        "catalog-queries",
        "worker",
        "report",
    ):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, RuntimeError, OSError, subprocess.SubprocessError) as error:
        # Native helpers redact runtime errors; configuration/endpoint contents
        # are never included in the exception text.
        raise SystemExit(f"Native compatibility scenario failed: {error}") from None


if __name__ == "__main__":
    main()
