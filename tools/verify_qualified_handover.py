"""Verify ordinary controller activation using the actual archived US1 receipts."""

import argparse
from pathlib import Path

from compatibility_fixture import CycleFixture
from compatibility_handover_case import run
from compatibility_inspection import inspect
from compatibility_preservation import snapshot
from compatibility_reference import authorization_policy, verify_installed_reference
from compatibility_scenarios import connections, load, worker
from native_fixture import digest, load_config, write_json


def verify(args):
    qualification = args.qualification
    profile_path = qualification / "core-records-profile.json"
    profile = load(profile_path)
    summary = load(qualification / "summary.json")
    if (
        summary["profile_sha256"] != digest(profile_path)
        or summary["worker_sha256"] != digest(args.worker)
        or profile["qualification_scope"] != "core_records"
        or profile["certified_capabilities"] != ["native.records"]
        or summary["story_tests_passed"] != 9
        or summary["native_case_executions"] != 30
    ):
        raise ValueError("The compiled worker or qualification scope differs from the passed suite")
    for case, receipt in profile["acceptance"].items():
        if (
            not receipt["passed"]
            or digest(qualification / (case + ".json")) != receipt["artifact_sha256"]
        ):
            raise ValueError("An actual archived acceptance receipt is missing or changed")
    # This operator helper uses exactly the scenario modules embedded in the
    # tested binary. Workspace edits cannot silently change post-suite activation.
    source = next(qualification.glob("case-*/case.sources"))
    for archived in source.glob("*.py"):
        current = Path(__file__).parent / archived.name
        if not current.is_file() or digest(current) != digest(archived):
            raise ValueError("Scenario source changed after the complete story run")
    settings = load(args.settings)
    reference = CycleFixture(load_config(Path(settings["fixture_config"])))
    read_path = Path(settings["read_worker_settings"])
    reads = connections(load(read_path), read_path.parent)
    bindings = connections(settings["databases"], args.settings.parent)
    patch = load(qualification / "patch-manifest.json")
    queries = load(source / "catalog-queries.json")
    if not args.output.is_absolute() or args.output.exists():
        raise ValueError("Select a fresh absolute qualified-handover evidence directory")
    args.output.mkdir(mode=0o700)
    (args.output / Path(__file__).name).write_bytes(Path(__file__).read_bytes())
    results = []
    for target in ("openmis", "legacy"):
        evidence = args.output / ("to-" + target)
        evidence.mkdir(mode=0o700)
        identity = verify_installed_reference(reference, profile, patch)
        reads["project_level_authorization"] = authorization_policy(reference)[
            "project_level_authorization"
        ]
        observation = inspect(reference, profile, bindings, reads, queries, identity)
        write_json(evidence / "inspection.json", observation)
        assessed = worker(
            args.worker,
            dict(
                reads,
                assessment={
                    "profile": str(profile_path),
                    "observation": str(evidence / "inspection.json"),
                    "databases": bindings,
                },
            ),
            evidence,
            "qualified-assessment",
            "assess",
        )
        if assessed["assessment"]["state"] != "compatible" or assessed["assessment"][
            "certified_capabilities"
        ] != ["native.records"]:
            raise ValueError("Fresh production assessment did not qualify the core record scope")
        write_json(evidence / "compiled-inspection.json", assessed["observation"])
        result = run(
            "handover-writer-exclusion",
            target,
            reference,
            settings["cycles"],
            args.worker,
            profile_path,
            evidence / "compiled-inspection.json",
            evidence,
            lambda: snapshot(
                reference,
                queries,
                role=bindings["main"]["connection"]["role"],
                socket=reference.mount + "/socket",
                root=Path(reads["storage"]["committed_root"]),
            ),
        )
        if (
            result["candidate_fixture"]
            or result["controller_receipt"]["verified_checks"]["assessment"]["candidate_fixture"]
        ):
            raise ValueError("Qualified activation used an unqualified fixture exception")
        verify_installed_reference(reference, profile, patch)
        if digest(args.worker) != summary["worker_sha256"]:
            raise ValueError("The qualified worker changed during activation")
        write_json(
            evidence / "result.json",
            dict(
                result,
                format="openmis.qualified-handover-evidence/1",
                fixture_only=True,
                qualification_scope="core_records",
                worker_sha256=summary["worker_sha256"],
            ),
        )
        results.append(
            {
                "target": target,
                "path": str((evidence / "result.json").relative_to(args.output)),
                "sha256": digest(evidence / "result.json"),
                "status": "passed",
                "candidate_fixture": False,
            }
        )
    write_json(
        args.output / "summary.json",
        {
            "format": "openmis.qualified-handover-evidence/1",
            "status": "passed",
            "fixture_only": True,
            "scope": "native.records",
            "full_product_qualified": False,
            "profile_sha256": digest(profile_path),
            "worker_sha256": summary["worker_sha256"],
            "directions": results,
        },
    )
    print(
        "Ordinary qualified controller activation passed in both directions on the disposable fixture."
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("qualification", "settings", "worker", "output"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        verify(args)
    except (OSError, ValueError, RuntimeError, KeyError) as error:
        parser.exit(
            1,
            f"Qualified fixture activation failed ({type(error).__name__}); inspect retained evidence.\n",
        )


if __name__ == "__main__":
    main()
