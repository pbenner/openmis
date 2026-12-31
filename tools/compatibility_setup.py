"""Bind a prepared physical-copy fixture to repeatable native story scenarios.

This provisions a separate read harness and private configuration, never a native
writer or qualification receipt. All deployment roots and executables are inputs.
"""

import argparse
import hashlib
import json
import re
import uuid
from pathlib import Path

from compatibility_cycles import active_legacy, control_database
from compatibility_fixture import CycleFixture, private
from compatibility_generation import control_binding
from compatibility_inspection import inspect
from compatibility_reference import authorization_policy, verify_installed_reference
from compatibility_scenarios import connections, load, worker
from native_fixture import digest, load_config, write_json
from native_oracle import NativeOracle, dto, type_id


def candidate_profile(source, root, scenario):
    """Bind this fixture to the local adapter. Never carry acceptance across revisions."""
    workspace = Path(__file__).resolve().parent.parent
    profile = load(source)
    adapter = workspace / "crates/compatibility/src"
    inventory = {
        str(p.relative_to(adapter)): digest(p) for p in sorted(adapter.rglob("*")) if p.is_file()
    }
    inventory.update(
        {
            "workspace-manifest": digest(workspace / "Cargo.toml"),
            "dependency-lock": digest(workspace / "Cargo.lock"),
        }
    )
    profile.update(
        id=f"openbis-7.0.0-openmis-null-array-history-1-{scenario}-candidate",
        adapter_revision=hashlib.sha256(
            json.dumps(inventory, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest(),
        acceptance={},
    )
    selected = root / "candidate-profile.json"
    write_json(selected, profile)
    write_json(root / "adapter-files.json", inventory)
    return selected


def seed_values(reference, placement, output):
    """Retain an explicit native-created input for the complete read value matrix."""
    oracle = NativeOracle(reference, {"namespace": "OM_FIXTURE"}, client_directory="client")
    token = reference.login()
    properties = {
        "OM_FIXTURE_XML": "<fixture><value>native read coverage</value></fixture>",
        "OM_FIXTURE_ARRAY_STRING": ["", None, "native coverage"],
        "OM_FIXTURE_ARRAY_INTEGER": [None, -2, 9007199254740993],
        "OM_FIXTURE_ARRAY_REAL": [None, -1.25, 1000.0],
        "OM_FIXTURE_ARRAY_TIMESTAMP": [None, "2026-01-02 03:04:05 +0000"],
    }
    try:
        result = oracle.request(
            "createSamples",
            [
                token,
                [
                    dto(
                        "sample.create.SampleCreation",
                        typeId=type_id("OM_FIXTURE_RECORD"),
                        spaceId=dto("space.id.SpacePermId", permId=placement["space"]),
                        projectId=dto("project.id.ProjectPermId", permId=placement["project"]),
                        experimentId=dto(
                            "experiment.id.ExperimentPermId", permId=placement["collection"]
                        ),
                        properties=properties,
                    )
                ],
            ],
        )
        if len(result) != 1:
            raise ValueError("Native value coverage preparation failed")
        write_json(
            output,
            {
                "origin": "native-api",
                "fixture_only": True,
                "identity": result[0],
                "properties": properties,
                "purpose": "Explicit XML and nullable/empty array inputs for read preservation; created before the observation window.",
            },
        )
    finally:
        reference.rpc("logout", [token])


def prepare(args):
    reference = CycleFixture(load_config(args.fixture_config))
    preparation = load(reference.root / "preparation.json")
    if (
        preparation.get("database_copy") != "physical-basebackup"
        or preparation.get("installation") != reference.prefix
    ):
        raise ValueError("An isolated physical-copy fixture is required")
    for path in (args.output, args.worker, args.fencing_probe, args.control_manifest):
        if not path.is_absolute() or path.is_symlink():
            raise ValueError("Explicit absolute unredirected fixture bindings are required")
    if args.output.exists() or not args.output.parent.is_dir():
        raise ValueError("Select a fresh output directory with an existing parent")
    if not re.fullmatch(r"[A-Za-z0-9_-]+", args.share):
        raise ValueError("Invalid explicitly selected native share")
    profile, patch = load(args.profile), load(args.patch_manifest)
    identity = verify_installed_reference(reference, profile, patch)
    policy = authorization_policy(reference)
    epoch = active_legacy(reference)
    args.output.mkdir(mode=0o700)
    label = "read_" + uuid.uuid4().hex[:12]
    manifest = control_database(reference, args.control_manifest, epoch, label=label)
    binding, control = control_binding(reference, manifest, args.worker, epoch=epoch, label=label)
    control["url_file"] = str(binding / "control-runtime-host.url")
    system_identifier = reference.rows(
        "postgres", "SELECT system_identifier::text AS identity FROM pg_control_system()"
    )[0]["identity"]
    databases = {}
    physical_databases = []
    for name, database in (
        ("main", "openbis_prod"),
        ("messages", "messages_prod"),
        ("pathinfo", "pathinfo_prod"),
    ):
        read = reference.root / "private" / (name + "-read.url")
        operator = reference.root / "private" / (name + "-operator.url")
        if not read.is_file() or not operator.is_file():
            raise ValueError("Provision the physical fixture reader and operator endpoints first")
        databases[name] = {
            "connection": {"url_file": str(read), "database": database, "role": "fixture_reader"},
            "system_identifier": system_identifier,
        }
        physical_databases.append(
            {
                "resource": "native-" + name,
                "connection": {
                    "url_file": str(operator),
                    "database": database,
                    "role": "fixture_operator",
                },
                "system_identifier": system_identifier,
                "retired_roles": [f"fixture_legacy_{epoch}"],
                "recovery_role": "fixture_recovery",
            }
        )
    stores = reference.rows("openbis_prod", "SELECT code,uuid FROM data_stores ORDER BY code")
    if args.default_datastore not in {s["code"] for s in stores}:
        raise ValueError("Default datastore is absent from the native registry")
    state, staging = args.output / "file-state", args.output / "file-staging"
    state.mkdir(mode=0o700)
    staging.mkdir(mode=0o700)
    storage = {
        "resource": "storage-main",
        "committed_root": str(reference.root / "content/store"),
        "state_root": str(state),
        "staging_root": str(staging),
        "stores": [dict(s, share=args.share, relative_prefix=args.share) for s in stores],
        "pathinfo": databases["pathinfo"]["connection"],
        "system_identifier": system_identifier,
    }
    read_settings = {
        "control": control,
        "main": databases["main"]["connection"],
        "installation": reference.prefix,
        "actor": "fixture_admin",
        "storage": storage,
        "project_level_authorization": policy["project_level_authorization"],
    }
    read_settings = connections(read_settings, binding)
    worker(args.worker, read_settings, args.output, "bind-storage", "bind-storage")
    private(args.output / "read-worker.json", json.dumps(read_settings, indent=2) + "\n")
    observed = inspect(
        reference, profile, databases, read_settings, load(args.catalog_queries), identity
    )
    write_json(args.output / "inspection.json", observed)
    assessed = worker(
        args.worker,
        dict(
            read_settings,
            assessment={
                "profile": str(args.profile),
                "observation": str(args.output / "inspection.json"),
                "databases": databases,
            },
        ),
        args.output,
        "assessment",
        "assess",
    )
    if assessed["assessment"]["state"] != "incomplete" or any(
        i["category"] != "acceptance-evidence" for i in assessed["assessment"]["issues"]
    ):
        raise ValueError("Prepared fixture does not match the compiled candidate adapter")
    write_json(args.output / "compiled-inspection.json", assessed["observation"])
    workers = []
    for family in ("as", "dss", "afs"):
        info = json.loads(
            reference.engine(
                ["inspect", "--format", "{{json .}}", reference.prefix + "-" + family]
            ).stdout
        )
        if info["Config"]["Labels"].get("openmis.epoch") != str(epoch):
            raise ValueError("Native worker generation differs")
        workers.append(
            {
                "resource": "native-" + family,
                "container_id": info.get("Id", info.get("ID")),
                "kind": "storage",
                "writable_roots": [str(p) for p in reference.runtime_roots()],
                "readonly_files": [str(reference.root / f"start-{family}.sh")],
                "storage": None,
            }
        )
    drains = []
    for resource, kind, path in (
        ("as-journal", "journal", "installed/servers/openBIS-server/jetty/logs/transaction-logs"),
        ("afs-journal", "journal", "content/transactions"),
        ("dss-queue", "queue", "installed/datastore_commandqueue/commandQueue"),
        ("incoming-default", "transfer", "content/incoming-default"),
        ("session-workspace", "transfer", "content/store/sessionWorkspace"),
        ("pending-shredder", "queue", "content/store/.SHREDDER"),
        ("post-registration-cleanup", "queue", "content/post-registration/cleanup-tasks"),
    ):
        drains.append(
            {
                "resource": resource,
                "kind": kind,
                "path": str(reference.root / path),
                "native_command_queue": resource == "dss-queue",
            }
        )
    template = {
        "physical": {
            "installation": reference.prefix,
            "epoch": epoch,
            "control": control,
            "databases": physical_databases,
            "workers": workers,
            "engine": reference.config["container_command"],
            "engine_environment": reference.config["container_env"],
            "timeout_seconds": 30,
            "report": str(args.output / "retirement.json"),
        },
        "databases": {name: "native-" + name for name in databases},
        "drains": drains,
        "compatibility_report_id": "fixture-candidate",
        "handover_id": None,
        "action": "retire",
        "profile": str(args.profile),
        "observation": str(args.output / "compiled-inspection.json"),
    }
    private(args.output / "retirement-template.json", json.dumps(template, indent=2) + "\n")
    placement = reference.rows(
        "openbis_prod",
        "SELECT s.code AS space,p.perm_id AS project,e.perm_id AS collection FROM experiments_all e JOIN projects p ON p.id=e.proj_id JOIN spaces s ON s.id=p.space_id WHERE s.code='OM_FIXTURE' AND p.code='PROJECT' AND e.code='COLLECTION'",
    )
    if len(placement) != 1:
        raise ValueError("The seeded disposable probe placement is missing")
    seed_values(reference, placement[0], args.output / "native-value-preparation.json")
    settings = {
        "format": "openmis.compatibility-scenarios/1",
        "fixture_config": str(args.fixture_config),
        "read_worker_settings": str(args.output / "read-worker.json"),
        "databases": databases,
        "probe_placement": placement[0],
        "cycles": {
            "control_manifest": str(args.control_manifest),
            "retirement_template": str(args.output / "retirement-template.json"),
            "fencing_probe": str(args.fencing_probe),
            "default_datastore": args.default_datastore,
        },
    }
    private(args.output / "scenarios.json", json.dumps(settings, indent=2) + "\n")
    write_json(
        args.output / "preparation.json",
        {
            "fixture_only": True,
            "compatibility_certified": False,
            "native_writer_created": False,
            "settings": str(args.output / "scenarios.json"),
            "adapter_revision": assessed["observation"]["adapter_revision"],
        },
    )
    print("Private native scenario bindings prepared; no writer or qualification issued.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in (
        "fixture-config",
        "control-manifest",
        "output",
        "worker",
        "fencing-probe",
        "profile",
        "patch-manifest",
        "catalog-queries",
    ):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--default-datastore", required=True)
    parser.add_argument("--share", required=True)
    parser.add_argument("--fixture-only", required=True, action="store_true")
    args = parser.parse_args()
    try:
        prepare(args)
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(
            1,
            f"Fixture bindings failed ({type(error).__name__}); retained preparation requires inspection.\n",
        )


if __name__ == "__main__":
    main()
